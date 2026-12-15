"""Run from rust/ after an offline release build in D:\\onl-target\\handles.

python -B tools/handles.py pipe edit mixed
python -B tools/handles.py note create tabs typing list help picture video voice recording ai
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import msvcrt
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

import stress

ROOT = Path(r'D:\onl-test\handles')
TARGET = Path(r'D:\onl-target\handles')
EXE = TARGET / 'release' / 'OpenNote.exe'
UI = ('note', 'create', 'tabs', 'typing', 'list', 'help', 'picture', 'video', 'voice', 'recording', 'ai')


def saved_edit(folder, heading, edit):
    create = stress.api(stress.K, 'CreateFileW', w.HANDLE, w.LPCWSTR, w.DWORD, w.DWORD,
                        c.c_void_p, w.DWORD, w.DWORD, w.HANDLE)
    # Share deletion so the checker cannot prevent an atomic replacement.
    handle = create(str(folder / 'notes.json'), 0x80000000, 7, None, 3, 0, None)
    if handle == c.c_void_p(-1).value:
        if c.get_last_error() in (2, 5, 32):
            return False
        raise c.WinError(c.get_last_error())
    with os.fdopen(msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY), 'r', encoding='utf-8-sig') as file:
        return any(n['heading'] == heading and n['text'].endswith(edit) for n in json.load(file)['notes'])


def external(case, folder, count, env):
    probe = TARGET / 'handles-probe.exe'
    sp.run(['rustc', '--edition=2021', '-O', stress.TOOLS / 'handles_probe.rs', '-o', probe],
           env=env, check=True)
    model = stress.fixture(folder, 30, media=case == 'mixed')
    settings_path = folder / 'settings.json'
    settings = json.loads(settings_path.read_text(encoding='utf-8'))
    for action in ('newNote', 'toggleAll', 'notesList', 'pickNotes', 'savedNotes', 'apiKeys', 'help', 'quit', 'fade'):
        settings[f'{action}Hotkey'] = ''
    settings_path.write_text(json.dumps(settings), encoding='utf-8')
    with stress.running(folder, EXE) as app:
        assert 'Stress 29' in app.request('list', '--all')
        for i in range(count + 1):
            if i in (0, count // 4, count // 2, count):
                time.sleep(3)
                assert app.proc.poll() is None
                row = sp.check_output([probe, str(app.proc.pid)], text=True, creationflags=sp.CREATE_NO_WINDOW).strip()
                assert 'typed=0 ' not in row
                print(f'{case} {i}: {row}', flush=True)
            if i == count:
                break
            if case == 'pipe':
                assert 'Stress 29' in app.request('list', '--all')
                continue
            start = time.monotonic()
            if case == 'mixed':
                which = i % 2
                note = model[8 + which]
                win = stress.until(lambda: stress.window_at(app.proc, note['x'], note['y']))
                stress.play_attachment(win, ('voice', 'video')[which])
            edits = range(i * 10, (i + 1) * 10) if case == 'mixed' else (i,)
            for j in edits:
                heading = f'Stress {j % 30}'
                edit = f'edit {j}'
                assert 'Added to note' in app.request('add', heading, '--text', edit)
                # Confirm each edit passes the app's real save debounce.
                stress.until(lambda: saved_edit(folder, heading, edit))
            if case == 'mixed':
                time.sleep(max(0, start + 9.5 - time.monotonic()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('cases', nargs='+', choices=('pipe', 'edit', 'mixed', *UI))
    parser.add_argument('--count', type=int, help='override the repetition count')
    args = parser.parse_args()
    if args.count is not None and args.count < 1:
        parser.error('--count must be positive')
    stress.K.SetErrorMode(0x8003)
    stress.checked(stress.api(stress.U, 'SetThreadDpiAwarenessContext', c.c_void_p, c.c_void_p)(-4))
    assert ROOT.resolve() == ROOT and ROOT.is_dir()
    env = {**stress.ENV, 'CARGO_TARGET_DIR': str(TARGET)}
    for case in args.cases:
        folder = Path(tempfile.mkdtemp(prefix=f'{case}-', dir=ROOT))
        defaults = {'pipe': 1000, 'edit': 1000, 'typing': 1000, 'note': 300, 'mixed': 60}
        count = args.count or defaults.get(case, 100)
        print(f'{case}: {count} repetitions, {folder}', flush=True)
        if case in UI:
            sp.run(['cargo', 'test', '--offline', '--release', '-p', 'opennote-app', '--lib', 'measure_handles',
                    '--', '--ignored', '--nocapture', '--test-threads=1'], cwd=stress.TOOLS.parent, check=True,
                   env={**env, 'OPENNOTE_HANDLE_DIR': str(folder), 'OPENNOTE_HANDLE_CASE': case,
                        'OPENNOTE_HANDLE_COUNT': str(count), 'TEMP': str(folder), 'TMP': str(folder)})
        else:
            external(case, folder, count, env)


if __name__ == '__main__':
    main()
