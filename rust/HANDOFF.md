# The Rust port: where it stands, how to go on

Paused on 2026-12-15 at the owner's word. Read this, then `DESIGN.md` (why it is built this way) and `JOBS.md` (rules for whoever writes a part). Delete this file when the port is finished.

## What was asked

1. Four new features in a separate app, "Open Note Lab" 3.0.0, with its own data folder so nobody's notes are at risk: strikethrough anywhere, notes put together as tabs (the target swells, the dragged note is sucked in), videos in notes, voice recording in notes. **Done in C#** (`src/OpenNote` on this branch, built in `publish/OpenNoteLab`).
2. That app rewritten in Rust: same looks and features, faster, smooth. **In progress.**

The owner's priorities: **the notes themselves must look and feel as close to the C# as possible** (that includes the merge effect); for the other windows about 90 % is enough, people rarely open them. Nothing is pushed to GitHub or the Store without the owner's yes. Codex: normal speed (not "fast"), `gpt-6.2-sol` at medium or high, `gpt-6.2-astra` only for the one independent review at the end.

## Where the code is

Everything is in local branches on this PC. **Nothing of it is on GitHub.** `lab/3.0` is the branch everything gets merged into; the others were started from it and have it merged in.

| Branch | Worktree | State |
|---|---|---|
| `lab/3.0` | `D:\open-note-lab` | Done: `core` (notes, settings, texts, AI: checked against the C#), `platform` (Windows services, recorder, player), `ui` (windows, text editor, menus, drawing), and the app around the windows (tray, hotkeys, single copy, agents command, saving after a crash). The windows here are still stubs. |
| `lab/rust-notes` | `D:\onl-wt\notes` | The note window and `note_manager.rs`. Opens real notes and looks nearly the same as the C#. Last commit is WIP: rounding of the star and header, and WPF's spacing of bold text. **Input was not tested**: typing, Vietnamese, lists, ticking, undo, shortcuts, menus. |
| `lab/rust-cards` | `D:\onl-wt\cards` | How-to card, AI keys, language picker: all written. The card is 2-6 % of pixels off. Keys window looks right, but its C# pictures are cut off at the edges: take them again. Picker not compared. Animations, copy, listen and language menu not checked. |
| `lab/rust-lists` | `D:\onl-wt\lists` | Notes list, "choose notes", AI popup, archive bin: all written, scripted session passed. Bin 0.1 % off (10 % with a note over it), AI popup 4-7 %. The other two were pictured at different sizes on each side: take them again. |
| `lab/rust-media` | `D:\onl-wt\media` | Pictures, video and voice in a note: written and wired up, comparison only begun. Recorder and player with real devices not tried. Touches `ui/src/editor`. |
| `lab/rust-motion` | `D:\onl-wt\motion` | **Nothing written yet**; it equals `lab/rust-notes`. To do: `tabs.rs`, `motion.rs`, `media.rs` in `views/note_window/` (tabs, dragging, throwing, shaking, swell and suck-in, the recording bar). |

On 2026-12-15 `cargo test -p opennote-app -p opennote-ui` passed on cards, lists, media and notes as committed.

## Next steps

1. Finish the note window (`lab/rust-notes`): looks at 100/125/150 %, then input.
2. Tabs, motion and recording (`lab/rust-motion`, brief `motion.md`).
3. Finish media; quick corrections in cards and lists, no more than the 90 % above.
4. Merge all into `lab/3.0`. Both notes and media changed `ui`'s editor, and lists changed `core/src/translations.rs`: look at those merges.
5. `app.rs`: `SessionEnd::watch(|| run::with(App::session_ending))` panics if Windows ends the session while the app is in the middle of something. It needs a version of `run::with` that doesn't (not written yet).
6. Compare with the C#: files byte for byte, every window by picture, behavior by script; memory, CPU, disk.
7. Before anything is released: code review with a review skill, an independent Codex review, a C#/Rust comparison, failure tests (broken files, full disk, no write permission, microphone unplugged, broken or huge video, killed while saving, hundreds of notes opened, closed, merged and split, a long run watching memory and CPU) and an upgrade from sample 2.0.0 data. Never with the owner's real notes.

Known differences to list at the end: no accessibility tree for screen readers, gray instead of ClearType text smoothing in framed windows, a picture always on a line of its own, Tab indents the whole wrapped line, very tall menus are cut off.

## Bugs found on the way, fixed on `lab/3.0`

- `WinId::NONE.exists()` said yes, so the notes list, keys window and how-to card would never have opened.
- The shared picture decoder died with the thread that made it: the next picture crashed the app. Test: `ui/tests/picture_threads.rs`.

## Tools

- Build: `C:\msys64\ucrt64\bin` first on PATH, `CARGO_TARGET_DIR=D:\onl-target\<main|cards|lists|media|notes|motion>`, `cargo build --offline`. Toolchain is in `rust-toolchain.toml`.
- Run with test data: `--data D:\onl-test\<something>`.
- `tools/compare.py <C# folder> <Rust folder> <out folder>`: pictures of the same name side by side, how much differs, differences in red. C# pictures: `D:\onl-test\cards\pictures` (`wpf-*`), `D:\onl-test\lists\reference-en` and `reference-vi`.
- `D:\onl-handoff`: the briefs given for each part, Codex logs and session histories, `run.sh <job> <model> <effort>` (its paths point to the folder it lies in; put it next to the briefs).
- Codex loses its connection again and again once a session holds several megabytes of pictures: start a fresh session with a short written hand-over instead of resuming, and have it look at few pictures.
- `D:\onl-target` (6.6 GB) can be deleted at any time; it only costs a rebuild.

## Update 2026-12-15 (second day)

All branches are merged into `lab/3.0`: the Rust app opens real notes with the same windows as the C# (about 1.3 % of pixels differ), uses ~15 MB private memory against ~58 MB for the C# lab, and 0 % CPU at rest. An independent review (`D:\onl-handoff\review-report.md`, 26 findings) was fixed on `lab/rust-fixes` and merged. The stress/soak/disk/media job runs on `lab/rust-stress` (worktree `D:\onl-wt\stress`), not yet merged.

**Bugs the review found that the C# app has too** (the C# was the model, so they are in the shipped 2.0.0 as well, check before the next release): startup cleanup following a junction and deleting files outside the data folder; two copies running on one data folder through different spellings of its path; `--exit` quitting after a failed save; a newer-version `notes.json` rewritten in the old schema; a completed temp save lost after a crash; export overwriting an existing `.tmp` sibling; large video export freezing the app; API key shown in the notification of a settings syntax error; cutting text together with an attachment losing the text on paste; a failed attachment copy deleting the selection; copying a whole line losing its final line break. Details and the Rust fixes are in the report and in the commit `95bf858`.

Left to the owner: HTTPS-only for custom AI providers (#20), a stalled file operation during an agent command (#22), cleaning old read-only video copies (#26).

**State at the end of 2026-12-15:** `lab/3.0` (commit after `befa86e`) holds everything, including the stress job (`rust/tools/stress.py`, lifecycle/motion churn tests, disk-full and lock tests, media tests, upgrade both ways with the C# lab). Results: 240 churn rounds and a 30-minute soak with 30 notes without panic; private memory 25→34 MB (peak 78 MB), handles 473→651 (peak 776) over 30 min with 600 edits, which deserves a look before release (a slow handle leak is possible); a 20000x20000 PNG no longer freezes the UI. Release build `D:\onl-target\main\release\OpenNote.exe` starts with 12 MB private, 11 windows, clean exit, windows 1.3 % of pixels from the C#. Not done: a packaged installer, the Store, a second independent review of the fixes, real microphone/IME/power-loss tests, a human walk through every feature with real mouse and keyboard.

## Day 3 (2026-12-16) status
Merged into lab/3.0: handle-leak check (no real leak), mic button beside the pin + 3.0.0 what's-new note (a28e70a). User tested recording on a real mic: OK; tested the Rust build by hand: all OK.
Running when paused (worktrees, uncommitted until they finish; commit for them, sandbox cannot make index.lock): lab/rust-fixes2 (D:\onl-wt\fixes2, 16 review-2 findings, report D:\onl-handoff\review2-report.md) and lab/rust-tabsnote (D:\onl-wt\tabsnote, what's-new note as a group of 7 language tabs, brief scratchpad jobs\tabsnote.md).
User authorised (2026-12-16): upgrade test of the Rust build on his own PC with his real notes (BACK UP %LOCALAPPDATA%\OpenNote first), push to GitHub, package and submit 3.0.0 to Partner Center (he logs in himself; never type passwords/codes).
Release steps left: merge fixes2 + tabsnote, run `cargo test --offline --workspace -- --test-threads=1`; set AppIdentity::IS_LAB=false (rust/core/src/app_identity.rs), version 3.0.0; release build; upgrade test; push; package. Tools installed: D:\onl-tools\sdk\bin\10.0.28000.0\x64\makeappx.exe, D:\onl-tools\inno\ISCC.exe (Inno Setup 7.1.1). build/package.ps1 is C#-only: needs a Rust variant (manifest packaging/msix/AppxManifest.xml keeps the same Identity as 2.0.0, Version 3.0.0.0; exe 4.9 MB + opennote-ai 0.4 MB, no runtime). Accepted differences: no UIA tree, grayscale text, etc.

Known test quirk (2026-12-16): `views::ai_panel::tests::result_focus_keeps_the_note_active` fails in a full `opennote-app --lib` run (passes alone and in `views::` runs) after `app::tests::session_vote_waits_…` and `exit_cannot_succeed_until_a_finished_recording_is_published` (they create/destroy real windows and the process loses foreground rights). A test-order problem, not an app bug; the AI popup focus was verified by hand. The replay test now maps the Lab hotkey prefix of the recorded C# answers to AppIdentity::HOTKEY_PREFIX.
