# Porting the app crate: rules for every job

Read first: `DESIGN.md`, then `ui/examples/gallery.rs` and `ui/tests/scripted.rs` (how windows are made and driven), `app/src/app.rs`, `app/src/views/mod.rs`, `app/src/note_manager.rs` (what the app gives you).

**The bar.** The owner's words: the Rust app must look and behave *the same as the C# app*. The C# file and its XAML are the specification: every size, margin, padding, color, opacity, corner, font, weight, line height, hover and pressed state, focus look, tooltip, cursor, animation (duration, easing, order), key, text. Read them completely before writing; don't approximate from a screenshot, don't improve, don't simplify a detail away. Styles the XAML inherits (App.xaml, WPF's default templates) count too.

- Edit only the files your job names. If something in `ui/`, `platform/`, `core/` or another app file must change, make the smallest change that works and list it in your report (other jobs run in parallel in other worktrees, and all get merged).
- Keep the public signatures in the stubs: other jobs call them. You may add.
- Only the crates already there. Every text goes through `opennote_core::ui::t` / `t_with` with the same English key as the C#.
- `App` is borrowed while a handler runs: dialogs, message boxes and anything else with its own loop go through `opennote_ui::outside`; work on threads comes back with `opennote_ui::post`. A view's window may be destroyed in its own handler; `Destroyed` arrives after it.
- Idle cost is zero: no timer or frame callback left running, big bitmaps made when needed and dropped with the window. Nothing may panic on odd input (missing file, huge text, empty list).
- Build: PATH must start with `C:\msys64\ucrt64\bin`; set `CARGO_TARGET_DIR` to the folder your job names; always `--offline`. No warnings.
- **Never** run anything on the owner's real data (`%LOCALAPPDATA%\OpenNote`, `OpenNoteLab`), never start, stop or message a program you didn't start yourself, never move the real mouse or send real keys, never touch the real clipboard. Drive your own windows with `OPENNOTE_TEST_INPUT=1` and `PostMessage`, or `ui::run::{install, pump, with, picture}`.
- Compare with the C# app by picture. A built copy is in `D:\open-note-lab\src\OpenNote\bin\Debug\net10.0-windows\OpenNote.exe`; run it only with `--data <your own temp folder>` and stop only the process you started (`OpenNote.exe --data <same folder> --exit`). `tools/mkdata.py <folder> [lang]` makes sample data, `tools/shots.ps1` pictures a process's windows with PrintWindow. If a sandbox stops you from showing windows, use `ui::run::picture` (draws to memory) and say what you couldn't compare.
- Write a small test for logic that can break (parsing, layout math, state machines), in the file itself. Comments only for a why the code can't show. Plain, short code in the style of the files around it.
- `cargo fmt` is not used (lines are up to ~160 columns); don't reformat files.

**Report**: what is done, what differs from the C# and why, what you couldn't check, changes outside your files.

**No boxes on the owner's screen.** A test program that crashes must not show Windows' error box: build .NET test programs under `D:\onl-test` (its `Directory.Build.targets` takes care of it); anything else calls `SetErrorMode(0x8003)` first.
- Run the tests with `-- --test-threads=1`: several tests use a window and timeouts and fail by timing when run in parallel.
