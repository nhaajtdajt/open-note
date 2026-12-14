# Open Note Lab in Rust: how it is built

The C# app in `../src/OpenNote` (branch `lab/3.0`) is the **specification**: same look, same behavior, same texts, same files on disk. Nothing more, nothing less. Read the C# file before writing its Rust counterpart; its comments say why things are as they are. When the C# and the XAML disagree with this page, they win.

## Ground rules

- Windows only. Toolchain `1.97.0-x86_64-pc-windows-gnu` (`rust-toolchain.toml` pins it); put `/c/msys64/ucrt64/bin` first on PATH (no MSVC linker on this PC).
- Dependencies: `windows` 0.62, `serde`, `serde_json`. Nothing else. (The owner's rule is "no third-party packages"; these three are the minimum.)
- **Never touch the owner's data.** Run only with `--data <folder in a temp dir>`. Never start, stop or message the installed Open Note (`%LOCALAPPDATA%\Programs\Open Note`), never read `%LOCALAPPDATA%\OpenNote` or `OpenNoteLab`.
- **Never move the mouse or type on the owner's desktop.** Test by sending messages to our own windows (`PostMessage` WM_MOUSEMOVE / WM_LBUTTONDOWN / WM_KEYDOWN / WM_CHAR…) and picture windows with `tools/shots.ps1` (PrintWindow). All input handling must therefore use the coordinates and keys in the message, not `GetCursorPos`/`GetKeyState`, except while a button is held for a drag, where `tools/` can set a fake cursor (see Input below).
- Files mirror the C# ones, in snake_case: `Core/InlineMarkup.cs` → `core/src/inline_markup.rs`, `Views/NoteWindow.Tabs.cs` → `app/src/views/note_window/tabs.rs`.
- Small code: no abstraction nobody uses, comments only for a why the code can't show. Every non-trivial piece of logic has a test.
- `cargo build` without warnings, `cargo test` green, before you report done. Commit only your own files, on `lab/3.0`, small commits, no push.

## Workspace

Four crates, so several people can work at once without breaking each other's build:

```
rust/
  core/      opennote-core      port of src/OpenNote/Core/*: no windows, no user interface
  platform/  opennote-platform  everything Windows that isn't user interface (= Native/ and most of Services/):
                                displays, win32 helpers, hotkeys, tray icon, startup entry, Start menu shortcut, packaging,
                                memory, speech, voice_recorder, media_player, shell_media, spelling, ai_http, agent pipe (server
                                and client), clipboard, dialogs, single_instance. Plain functions and types; callbacks are closures.
  ui/        opennote-ui        the toolkit: gfx/ (Direct2D, DirectWrite, WIC, layered windows), events, the scheduler,
                                popup menus, tooltips, widgets, and editor/ (the rich text editor). Knows nothing about notes' files.
  app/       opennote-app       the app itself
    src/main.rs             = Program.cs (bin OpenNote.exe, windows subsystem)
    src/bin/opennote-ai.rs  the console command (bin opennote-ai.exe): only the pipe client, no UI code
    src/app.rs              = App.xaml.cs: the App struct, startup, shutdown
    src/note_manager.rs     = Services/NoteManager.cs
    src/views/              one file (or folder) per C# view
    build.rs                icon, manifest (per-monitor v2 DPI, common controls v6) and version through msys `windres`
  tools/     shots.ps1, mkdata.py and the comparison scripts
  oracle/    the C# program that records the original's answers, and the replay (see Checking)
```

Assets are the C# app's own files, embedded with `include_bytes!("../../../src/OpenNote/Assets/…")`.

## State and events

One UI thread. All state lives in one `App` struct reached through a thread-local. `opennote-ui` is generic over it (`ui::run::<A: Application>(app)`): the toolkit owns the window procedures, the queue and the scheduler, the app supplies `fn event(&mut self, win: WinId, e: Event) -> bool` and `fn paint(&mut self, win: WinId, c: &mut Canvas)`.

- Every window procedure turns messages into `Event`s and calls `App::dispatch(win, event)`. Win32 calls back into window procedures synchronously (SetWindowPos → WM_WINDOWPOSCHANGED…). If `App` is already borrowed, the event goes into a queue that is emptied as soon as the outer handler returns. Messages that need an answer at once (WM_NCHITTEST, WM_GETMINMAXINFO, WM_NCCALCSIZE) are answered from small per-window cells that need no `App`.
- Nothing that runs its own message loop may be called while `App` is borrowed: file dialogs, message boxes, the shell. Use `app.later(|app| …)` / `ui::dialogs::*` which run after the handler has returned and take the result in a closure.
- Moving a note is our own code (mouse capture + SetWindowPos), not Windows' SC_MOVE loop. Resizing by the edges uses WM_NCHITTEST and Windows' own loop (it does not hold `App`).
- Timers and animations go through one scheduler in `ui::time`: `app.timer(key, after, f)` and `Anim { from, to, start, ms, ease }` values read in `paint`. The loop waits without a timeout when nothing is running: **idle CPU is zero**. Animations tick at the monitor's rate, capped at 60.
- Background work (AI, copying videos, decoding, the pipe) runs on threads that send closures back with `ui::post(|app| …)`.
- "Show animations in Windows" off (SPI_GETCLIENTAREAANIMATION) turns every animation off, as in C#.

Input: `ui::input::cursor()` is the only way to ask where the mouse is outside an event. It returns the position of the last mouse message, or, while a drag has the capture, GetCursorPos — unless `OPENNOTE_TEST_INPUT=1` is set, then always the last message's. Modifier keys come from `ui::input::mods()`, which under that variable follows the WM_KEYDOWN/UP messages received.

## Drawing

- Notes, the how-to card, the bin, popups and tooltips are layered windows: a 32-bit premultiplied DIB, drawn by a software Direct2D DC render target, shown with UpdateLayeredWindow (its constant alpha is WPF's `Window.Opacity`). The notes list, AI keys and language windows are ordinary framed windows drawn the same way and blitted in WM_PAINT.
- No Direct3D device, no DirectComposition, no WebView: that is where memory goes. Release big bitmaps of hidden windows. `opennote_platform::memory::trim` does what `Native/Memory.cs` does.
- Units are DIPs with a per-window scale; per-monitor DPI v2. Layout rounds to whole pixels like WPF's UseLayoutRounding.
- Text is DirectWrite with grayscale antialiasing and the same font lists as the C# (`Consolas, Cascadia Mono, Segoe UI Symbol` …) through a custom font fallback, so ☐ ☑ use Segoe UI Symbol outlines. No color emoji.
- Shadows (WPF DropShadowEffect) are a blurred rounded rectangle kept as a nine-slice bitmap per radius.
- `gfx::Canvas` is the only drawing API the views use (rounded rectangles per corner, gradients, text, images, geometry, transforms, opacity layers, clip).

## The editor

Our own: RichEdit can't give WPF's line spacing, inline players and look. A document is a list of lines, each either styled spans (`StyledSpan` from core: bold, italic, color, strike) or one attachment. Positions are (line, UTF-16 offset).

- Same behavior as `NoteWindow.xaml.cs` + `RichText.cs`: lists, `/-` `/>`, ticking, strike, colors, pictures/videos/recordings as one big character, copy/paste formats (text, RTF in both directions, files, PNG/bitmap), 100 undo steps, locked notes, placeholder, selection colors, double/triple click, Ctrl+arrows, PageUp/Down, drag selection with autoscroll, thin scrollbar, Ctrl+wheel.
- Typing Vietnamese must work with UniKey/EVKey (they send backspaces and Unicode characters: WM_CHAR, VK_PACKET) and with Windows' own keyboards and IMEs (WM_IME_STARTCOMPOSITION / COMPOSITION with inline composition and the candidate window at the caret).
- Spelling: Windows' ISpellChecker in the learning language, checked in the background per changed line, red squiggles, suggestions in the right-click menu.
- One DirectWrite layout per line, cached until the line, width, font or colors change.

The same editor, with one line or plain text, is the text box everywhere else (title, search, keys, note style).

## Checking

1. **Core**: `oracle/` has a C# console program that calls the original Core functions and records inputs and outputs, and Rust replays them. Use rust-anything (built at `D:\ref-rust-anything`) to record, diff, fuzz (held-out inputs) and gate the functions it can bridge; plain recorded JSON lines for the rest. Port the xUnit tests of `tests/OpenNote.Tests` that test Core logic, with the same cases.
2. **Files**: a `notes.json` / `settings.json` / `.onote` written by either app opens in the other and saves back byte for byte the same.
3. **Look**: `tools/shots.ps1` pictures the same data folder in both apps; `tools/compare.py` puts them side by side and marks differences. Text may differ by antialiasing; positions, sizes, colors and wrapping may not.
4. **Behavior**: scripted message input against both data folders, then compare the saved files.
