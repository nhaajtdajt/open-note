"""Run from rust/ with the UCRT64 tools on PATH and CARGO_TARGET_DIR=D:\\onl-target\\stress.

Build with cargo build --offline --release -p opennote-app.
Run python -B tools/stress.py {soak,media,disk,upgrade,microphone}, one case per run.
All generated data and measurements land in fresh folders under D:\\onl-test\\stress.

For the Rust stress tests, set OPENNOTE_TEST_INPUT=1 and
OPENNOTE_MOTION_CHECK_DIR=D:\\onl-test\\stress. Run cargo test --offline --release
-p opennote-app --lib <note_churn|disk_full_retries> -- --ignored --nocapture --test-threads=1.
The microphone case expects a PC with no recording device and also runs the removal simulation.
"""

import argparse
import contextlib
import csv
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile
import threading
import time
import uuid
import zlib


TOOLS = Path(__file__).resolve().parent
ROOT = Path(r'D:\onl-test\stress')
TARGET = Path(r'D:\onl-target\stress')
BIN = Path(os.environ.get('OPENNOTE_STRESS_BIN', str(TARGET / 'release'))).resolve()
CSHARP = Path(r'D:\open-note-lab\publish\OpenNoteLab\OpenNote.exe')
ENV = {**os.environ, 'OPENNOTE_TEST_INPUT': '1'}
K = c.WinDLL('kernel32', use_last_error=True)
U = c.WinDLL('user32', use_last_error=True)


def api(dll, name, result, *args):
    f = getattr(dll, name)
    f.restype, f.argtypes = result, args
    return f


def checked(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


class Memory(c.Structure):
    _fields_ = [('cb', w.DWORD), ('faults', w.DWORD)] + [
        (name, c.c_size_t) for name in ('peak_working', 'working', 'peak_paged', 'paged',
                                      'peak_nonpaged', 'nonpaged', 'pagefile', 'peak_pagefile', 'private')]


class Thread(c.Structure):
    _fields_ = [(name, w.DWORD) for name in ('size', 'uses', 'tid', 'pid', 'base', 'delta', 'flags')]


def private_bytes(proc):
    handle = w.HANDLE(int(proc._handle))
    mem = Memory(cb=c.sizeof(Memory))
    checked(api(K, 'K32GetProcessMemoryInfo', w.BOOL, w.HANDLE, c.POINTER(Memory), w.DWORD)(handle, c.byref(mem), mem.cb))
    return mem.private


def sample(proc):
    handle = w.HANDLE(int(proc._handle))
    handles = w.DWORD()
    times = [c.c_uint64() for _ in range(4)]
    checked(api(K, 'GetProcessHandleCount', w.BOOL, w.HANDLE, c.POINTER(w.DWORD))(handle, c.byref(handles)))
    checked(api(K, 'GetProcessTimes', w.BOOL, w.HANDLE, *([c.POINTER(c.c_uint64)] * 4))(handle, *(c.byref(t) for t in times)))
    snapshot = api(K, 'CreateToolhelp32Snapshot', w.HANDLE, w.DWORD, w.DWORD)(4, 0)
    if snapshot == c.c_void_p(-1).value:
        raise c.WinError(c.get_last_error())
    try:
        entry = Thread(size=c.sizeof(Thread))
        first = api(K, 'Thread32First', w.BOOL, w.HANDLE, c.POINTER(Thread))
        next_entry = api(K, 'Thread32Next', w.BOOL, w.HANDLE, c.POINTER(Thread))
        threads = 0
        more = first(snapshot, c.byref(entry))
        while more:
            threads += entry.pid == proc.pid
            more = next_entry(snapshot, c.byref(entry))
    finally:
        api(K, 'CloseHandle', w.BOOL, w.HANDLE)(snapshot)
    return private_bytes(proc), handles.value, threads, (times[2].value + times[3].value) / 10_000_000


def notes_file(folder):
    return json.loads((folder / 'notes.json').read_text(encoding='utf-8-sig'))


def until(check, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(.025)
    raise AssertionError('condition timed out')


def note_windows(proc):
    windows = []
    callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    pid_of = api(U, 'GetWindowThreadProcessId', w.DWORD, w.HWND, c.POINTER(w.DWORD))
    title_of = api(U, 'GetWindowTextW', c.c_int, w.HWND, w.LPWSTR, c.c_int)

    @callback
    def collect(hwnd, _):
        pid = w.DWORD()
        pid_of(hwnd, c.byref(pid))
        if pid.value == proc.pid:
            title = c.create_unicode_buffer(100)
            title_of(hwnd, title, len(title))
            if title.value == 'OpenNote note':
                windows.append(hwnd)
        return True

    api(U, 'EnumWindows', w.BOOL, callback, w.LPARAM)(collect, 0)
    return windows


def heartbeat(hwnd):
    reply = c.c_size_t()
    send = api(U, 'SendMessageTimeoutW', c.c_ssize_t, w.HWND, w.UINT, w.WPARAM, w.LPARAM,
               w.UINT, w.UINT, c.POINTER(c.c_size_t))
    start = time.perf_counter()
    responsive = send(hwnd, 0, 0, 0, 2, 200, c.byref(reply))
    return (time.perf_counter() - start) * 1000 if responsive else float('inf')


def play_attachment(hwnd, tag):
    bounds = w.RECT()
    checked(api(U, 'GetClientRect', w.BOOL, w.HWND, c.POINTER(w.RECT))(hwnd, c.byref(bounds)))
    scale = api(U, 'GetDpiForWindow', w.UINT, w.HWND)(hwnd) / 96
    x = bounds.right // 2 if tag == 'video' else round(45 * scale)
    y = round((58 + (bounds.right / scale - 46) * 9 / 32 if tag == 'video' else 82) * scale)
    at = x | (y << 16)
    post = api(U, 'PostMessageW', w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
    checked(post(hwnd, 0x0201, 1, at))
    checked(post(hwnd, 0x0202, 0, at))


def window_at(proc, x, y):
    rect = w.RECT()
    bounds = api(U, 'GetWindowRect', w.BOOL, w.HWND, c.POINTER(w.RECT))
    return next((hwnd for hwnd in note_windows(proc)
                 if bounds(hwnd, c.byref(rect)) and (rect.left, rect.top) == (x, y)), None)


def fixture(folder, count, media=False):
    if media:
        sp.run([sys.executable, str(TOOLS / 'mkdata.py'), str(folder / 'sample'), 'en'], check=True)
        example = notes_file(folder / 'sample')['notes']
        for name in ('images', 'voice', 'videos'):
            shutil.move(folder / 'sample' / name, folder / name)
        picture = f'images/{uuid.uuid4().hex}.png'
        (folder / picture).write_bytes(png(32, 32))
    notes = [dict(id=str(uuid.uuid4()), heading=f'Stress {i}', text='base', state='Visible',
                  x=40 + (i % 5) * 190, y=60 + (i // 5) * 70, width=320, height=330)
             for i in range(count)]
    if media:
        for n in notes[:8]:
            n['text'] += f'\r\n![image]({picture})'
        notes[8]['text'] = next(line for line in example[3]['text'].splitlines() if line.startswith('![voice]'))
        notes[9]['text'] = next(line for line in example[3]['text'].splitlines() if line.startswith('![video]'))
    (folder / 'notes.json').write_text(json.dumps(dict(version=2, notes=notes, focusSet=[])), encoding='utf-8')
    settings = dict(uiLanguage='en', whatsNewSeen='tabs', allowAgents=True, autoStartConfigured=True,
                    keepNotesOnTop=False, fadeWhenInactive=False)
    (folder / 'settings.json').write_text(json.dumps(settings), encoding='utf-8')
    return notes


def png(width, height, rgba=False):
    def chunk(kind, body):
        return struct.pack('>I', len(body)) + kind + body + struct.pack('>I', zlib.crc32(kind + body))

    compressor = zlib.compressobj(1)
    pixel = b'\x81\xf2\xea\xf3' if rgba else b'\xfd'
    line = b'\0' + pixel * width
    pixels = b''.join(compressor.compress(line) for _ in range(height)) + compressor.flush()
    header = struct.pack('>IIBBBBB', width, height, 8, 6 if rgba else 0, 0, 0, 0)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', pixels) + chunk(b'IEND', b'')


class App:
    def __init__(self, folder, exe):
        self.folder, self.exe = folder, exe
        self.proc = sp.Popen([exe, '--data', folder], env=ENV, creationflags=sp.CREATE_NO_WINDOW)

    def pipe_name(self):
        assert self.proc.poll() is None, f'app exited with {self.proc.returncode}'
        native = str(self.folder).replace('/', '\\')
        instance = hashlib.sha256(native.upper().encode()).hexdigest()[:16].upper()
        return fr'\\.\pipe\OpenNote-agent-{instance}'

    def agent(self, *args):
        wait_pipe = api(K, 'WaitNamedPipeW', w.BOOL, w.LPCWSTR, w.DWORD)
        until(lambda: wait_pipe(self.pipe_name(), 1))
        command = [BIN / 'opennote-ai.exe'] if self.exe == BIN / 'OpenNote.exe' else [self.exe, '--agent']
        run = sp.run([*command, '--data', self.folder, *args], env=ENV, capture_output=True,
                     encoding='utf-8', errors='replace', timeout=15, creationflags=sp.CREATE_NO_WINDOW)
        assert run.returncode == 0, (run.returncode, run.stdout, run.stderr)
        return run.stdout

    def request(self, *args):
        import msvcrt
        name = self.pipe_name()
        create = api(K, 'CreateFileW', w.HANDLE, w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE)
        bad_handle = c.c_void_p(-1).value

        def connect():
            handle = create(name, 0xC0000000, 0, None, 3, 0x110000, None)
            if handle == bad_handle:
                error = c.get_last_error()
                if error in (2, 231):  # not listening yet, or still finishing the last request
                    return None
                raise c.WinError(error)
            return handle

        handle = until(connect)
        peek = api(K, 'PeekNamedPipe', w.BOOL, w.HANDLE, c.c_void_p, w.DWORD,
                   c.c_void_p, c.POINTER(w.DWORD), c.c_void_p)
        ready = w.DWORD()
        with os.fdopen(msvcrt.open_osfhandle(handle, os.O_BINARY | os.O_RDWR), 'r+b', buffering=0) as pipe:
            request = (json.dumps({'Args': args, 'Cwd': str(self.folder)}) + '\n').encode()
            assert pipe.write(request) == len(request)
            reply = bytearray()

            def read_reply():
                checked(peek(handle, None, 0, None, c.byref(ready), None))
                if ready.value:
                    reply.extend(pipe.read(ready.value))
                return b'\n' in reply

            until(read_reply)
        result = json.loads(reply)
        assert result['Code'] == 0, result['Output']
        return result['Output']

    def stop(self):
        if self.proc.poll() is None:
            try:
                sp.run([self.exe, '--data', self.folder, '--exit'], env=ENV, check=True, timeout=10,
                       creationflags=sp.CREATE_NO_WINDOW)
                self.proc.wait(12)
            finally:
                if self.proc.poll() is None:
                    self.proc.kill()
                    self.proc.wait()
        assert self.proc.returncode == 0, self.proc.returncode
        log = self.folder / 'error.log'
        if log.exists():
            errors = log.read_text(encoding='utf-8', errors='replace')
            assert 'panicked at' not in errors, errors
            print(f'{log}: {errors.strip()}')


@contextlib.contextmanager
def running(folder, exe=BIN / 'OpenNote.exe'):
    app = App(folder, exe)
    try:
        yield app
    finally:
        app.stop()


def soak(folder, seconds):
    model = fixture(folder, 30, media=True)
    with running(folder) as app, (folder / 'soak.csv').open('w', newline='') as file:
        assert 'Stress 29' in app.request('list', '--all')
        time.sleep(5)
        writer = csv.writer(file)
        writer.writerow(('seconds', 'private_bytes', 'handles', 'threads', 'cpu_seconds', 'cpu_percent_of_one_core'))
        start = time.monotonic()
        rows = []
        stop = threading.Event()

        def collect():
            for tick in [*range(0, seconds, 15), seconds]:
                if stop.wait(max(0, start + tick - time.monotonic())):
                    return
                elapsed = time.monotonic() - start
                private, handles, threads, cpu = sample(app.proc)
                prior = rows[-1] if rows else None
                percent = 100 * (cpu - prior[4]) / (elapsed - prior[0]) if prior else 0
                row = (round(elapsed, 3), private, handles, threads, round(cpu, 6), round(percent, 3))
                writer.writerow(row)
                file.flush()
                rows.append(row)

        worker = threading.Thread(target=collect)
        worker.start()
        played = 0
        try:
            for tick in range(0, seconds, 3):
                time.sleep(max(0, start + tick - time.monotonic()))
                if tick % 30 == 0:
                    index = (tick // 30) % 2
                    mounted = model[8 + index]
                    hwnd = until(lambda: window_at(app.proc, mounted['x'], mounted['y']))
                    play_attachment(hwnd, ('voice', 'video')[index])
                    played += 1
                n = model[(tick // 3) % len(model)]
                edit = f'edit {tick // 3}'
                app.request('add', n['heading'], '--text', edit)
                n['text'] += '\r\n' + edit
            worker.join()
        finally:
            stop.set()
            worker.join()
        assert len(rows) == (seconds + 14) // 15 + 1, 'incomplete metrics'
        print(f'{len(rows)} samples, {played} muted play requests; '
              f'first {rows[0]}, peak {tuple(map(max, zip(*rows)))}, last {rows[-1]}')
    assert_texts(folder, model)


def sparse(path):
    import msvcrt
    with path.open('wb') as file:
        handle = msvcrt.get_osfhandle(file.fileno())
        control = api(K, 'DeviceIoControl', w.BOOL, w.HANDLE, w.DWORD, c.c_void_p, w.DWORD,
                      c.c_void_p, w.DWORD, c.POINTER(w.DWORD), c.c_void_p)
        checked(control(handle, 0x900C4, None, 0, None, 0, c.byref(w.DWORD()), None))
        file.write(b'\x00\x00\x00\x18ftypmp42')
        file.flush()
        seek = api(K, 'SetFilePointerEx', w.BOOL, w.HANDLE, c.c_int64, c.c_void_p, w.DWORD)
        checked(seek(handle, 4 * 1024**3, None, 0))
        checked(api(K, 'SetEndOfFile', w.BOOL, w.HANDLE)(handle))
    blocks_high = w.DWORD()
    size = api(K, 'GetCompressedFileSizeW', w.DWORD, w.LPCWSTR, c.POINTER(w.DWORD))
    allocated = size(str(path), c.byref(blocks_high)) + (blocks_high.value << 32)
    assert path.stat().st_size == 4 * 1024**3 and allocated < 1024**2, (path, allocated)


def media(folder, _):
    model = fixture(folder, 1)
    files = [('images', 'png', 'image', png(32, 32)),
             ('videos', 'mp4', 'video', (TOOLS / 'media' / 'v.mp4').read_bytes()),
             ('voice', 'wav', 'voice', (TOOLS / 'media' / 'a.wav').read_bytes())]
    paths = {}
    for directory, ext, tag, good in files:
        (folder / directory).mkdir()
        wrong = files[1][3] if tag == 'image' else files[0][3]
        for kind, data in [('broken', b'broken attachment'), ('zero', b''), ('truncated', good[:len(good) // 3]), ('wrong', wrong)]:
            path = f'{directory}/{uuid.uuid4().hex}.{ext}'
            (folder / path).write_bytes(data)
            paths[f'{kind}-{tag}'] = (tag, path)
    huge_image = f'images/{uuid.uuid4().hex}.png'
    huge_video = f'videos/{uuid.uuid4().hex}.mp4'
    (folder / huge_image).write_bytes(png(20_000, 20_000, rgba=True))
    sparse(folder / huge_video)
    paths.update({'huge-image': ('image', huge_image), 'huge-video': ('video', huge_video)})
    # Startup cleans up unused assets: keep the fixtures in a closed note.
    contents = '\r\n'.join(f'![{tag}]({path})' for tag, path in paths.values())
    store = notes_file(folder)
    stash = dict(id=str(uuid.uuid4()), heading='Fixtures', text=contents, state='Hidden')
    store['notes'].append(stash)
    (folder / 'notes.json').write_text(json.dumps(store), encoding='utf-8')
    model.append(stash)
    with running(folder) as app:
        assert 'Stress 0' in app.agent('list')
        hwnd = until(lambda: note_windows(app.proc))[0]
        base = sample(app.proc)
        latencies, samples = [], []
        exercising = 'startup'
        stop = threading.Event()
        assert all((folder / path).is_file() for _, path in paths.values())

        def monitor():
            while not stop.is_set():
                latencies.append((exercising, heartbeat(hwnd)))
                samples.append(private_bytes(app.proc))
                stop.wait(.015)

        worker = threading.Thread(target=monitor)
        worker.start()
        try:
            for title, (tag, path) in paths.items():
                exercising = 'open ' + title
                before = set(note_windows(app.proc))
                text = f'![{tag}]({path})'
                output = app.agent('new', '--title', title, '--text', text)
                assert 'Created note ' in output, output
                if tag != 'image':
                    new = until(lambda: set(note_windows(app.proc)) - before)
                    assert len(new) == 1, new
                    exercising = 'play ' + title
                    play_attachment(new.pop(), tag)
                time.sleep(.15)
            time.sleep(4)
        finally:
            stop.set()
            worker.join()
        peak = max(samples)
        worst_case, worst = max(latencies, key=lambda item: item[1])
        timeouts = sum(ms == float('inf') for _, ms in latencies)
        print(f'{len(paths)} attachments, {len(latencies)} heartbeats, max {worst:.1f} ms ({worst_case}), '
              f'{timeouts} timeouts, peak private growth {(peak - base[0]) / 2**20:.1f} MiB')
        assert worst <= 200, 'UI did not answer within 200 ms'
        assert peak - base[0] < 192 * 2**20, 'media exceeded the 192 MiB private growth budget'
    actual = {n['heading']: n['text'] for n in notes_file(folder)['notes']}
    for title, (tag, path) in paths.items():
        assert actual[title] == f'![{tag}]({path})'


@contextlib.contextmanager
def locked(path):
    create = api(K, 'CreateFileW', w.HANDLE, w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p, w.DWORD, w.DWORD, w.HANDLE)
    handle = create(str(path), 0x80000000, 0, None, 3, 0, None)
    if handle == c.c_void_p(-1).value:
        raise c.WinError(c.get_last_error())
    try:
        yield
    finally:
        checked(api(K, 'CloseHandle', w.BOOL, w.HANDLE)(handle))


@contextlib.contextmanager
def deny_writes(folder):
    system_tool = Path(os.environ['SystemRoot']) / 'System32' / 'whoami.exe'
    user = next(csv.reader(sp.check_output([system_tool, '/user', '/fo', 'csv', '/nh'], text=True).splitlines()))
    sid = '*' + user[1]
    sp.run(['icacls.exe', folder, '/deny', sid + ':(WD,AD,DC)'], check=True, capture_output=True)
    try:
        yield
    finally:
        sp.run(['icacls.exe', folder, '/remove:d', sid], check=True, capture_output=True)


def disk(folder, _):
    for test in ('locked', 'denied'):
        data = folder / test
        data.mkdir()
        model = fixture(data, 1)
        file = data / 'notes.json'
        temp = data / 'notes.json.tmp'
        with running(data) as app:
            assert 'Stress 0' in app.agent('list')
            blockade = locked(file) if test == 'locked' else deny_writes(data)
            with blockade:
                if test == 'denied':
                    try:
                        (data / 'probe.tmp').touch()
                    except PermissionError:
                        pass
                    else:
                        raise AssertionError('directory still writable')
                app.agent('add', 'Stress 0', '--text', f'kept while {test}')
                time.sleep(1)
                assert temp.exists() == (test == 'locked')
                if test == 'locked':
                    temp_first = temp.stat().st_mtime_ns
                    until(lambda: temp.stat().st_mtime_ns > temp_first)
                else:
                    assert notes_file(data)['notes'][0]['text'] == 'base'
                    time.sleep(6)
                assert f'kept while {test}' in app.agent('read', 'Stress 0')
            model[0]['text'] += f'\r\nkept while {test}'

            def recovered():
                try:
                    return notes_file(data)['notes'][0]['text'] == model[0]['text']
                except (PermissionError, FileNotFoundError):
                    return False  # ReplaceFile can briefly deny reads during the swap.

            until(recovered)
        assert_texts(data, model)
        print(f'{test}: kept in memory, saved automatically once write access returned')


def upgrade(folder, _):
    for kind in ('mkdata', 'legacy'):
        data = folder / kind
        old_strike_text = 'The old version wrote {s}these braces{/s} literally.'
        migrated_text = r'The old version wrote \{s}these braces\{/s} literally.'
        if kind == 'mkdata':
            sp.run([sys.executable, str(TOOLS / 'mkdata.py'), str(data), 'en'], check=True)
            model = notes_file(data)['notes']
            title = 'Lonely'
        else:
            data.mkdir()
            model = fixture(data, 3)
            model[0].update(text='**bold**\r\n*italic*\r\n\u2610 Task', color='#D2E9FF',
                            font='Hand', opacity=.42, fontSize=19, isImportant=True, mark='daisy',
                            createdUtc='2026-01-02T03:04:05Z')
            image = f'images/{uuid.uuid4().hex}.png'
            (data / 'images').mkdir()
            (data / image).write_bytes(png(32, 32))
            model[1].update(state='Hidden', text=f'{old_strike_text}\r\n![image]({image})')
            model[2]['state'] = 'Archived'
            (data / 'notes.json').write_text(json.dumps(dict(version=1, notes=model, focusSet=[model[0]['id']])), encoding='utf-8')
            title = model[0]['heading']
        original = (data / 'notes.json').read_bytes()
        settings = (data / 'settings.json').read_bytes()
        with running(data) as app:
            before = app.agent('read', '--all')
            assert title in before
            assert (data / 'notes.json').read_bytes() == original
            assert (data / 'settings.json').read_bytes() == settings
            if kind == 'legacy':
                assert migrated_text in before
                assert (data / image).is_file()
                model[1]['text'] = model[1]['text'].replace(old_strike_text, migrated_text)
            app.agent('add', title, '--text', 'Round trip from Rust')
            from_rust = app.agent('read', '--all')
        next(n for n in model if n['heading'] == title)['text'] += '\r\nRound trip from Rust'
        assert_texts(data, model)
        saved = notes_file(data)
        assert saved['version'] == 2
        source = json.loads(original)
        for n in model:
            result = next(row for row in saved['notes'] if row['id'] == n['id'])
            for key in ('color', 'font', 'fontSize', 'opacity', 'isImportant', 'mark', 'isLocked', 'spellCheck', 'createdUtc'):
                if key in n:
                    assert result[key] == n[key], (key, n, result)
        assert saved['focusSet'] == source['focusSet']
        assert saved['groups'] == source.get('groups', [])
        copy = folder / f'{kind}-csharp'
        shutil.copytree(data, copy)
        with running(copy, CSHARP) as app:
            csharp = app.agent('read', '--all')
            path_text = lambda p: str(p).replace('/', '\\')
            normalize = lambda text, p: sorted(text.replace(path_text(p), '<data>').strip().split('\n\n\n'))
            assert normalize(csharp, copy) == normalize(from_rust, data), (csharp, from_rust)
            if kind == 'legacy':
                assert (copy / image).read_bytes() == (data / image).read_bytes()
            app.agent('add', title, '--text', 'Round trip from C#')
        next(n for n in model if n['heading'] == title)['text'] += '\r\nRound trip from C#'
        assert_texts(copy, model)
        print(f'{kind}: {len(model)} notes, Rust and C# round trip')


def microphone(folder, _):
    env = {**ENV, 'TEMP': str(folder), 'TMP': str(folder), 'CARGO_TARGET_DIR': str(TARGET),
           'OPENNOTE_EXPECT_NO_MICROPHONE': '1'}
    sp.run(['cargo', 'test', '--offline', '--release', '-p', 'opennote-app', '-p', 'opennote-platform',
            '--lib', 'microphone', '--', '--include-ignored', '--nocapture', '--test-threads=1'],
           cwd=TOOLS.parent, env=env, check=True)


def assert_texts(folder, model):
    fields = ('id', 'heading', 'text', 'state')
    project = lambda notes: sorted(tuple(n[k] for k in fields) for n in notes)
    actual, expected = project(notes_file(folder)['notes']), project(model)
    assert len(actual) == len(expected), (len(actual), len(expected))
    for a, e in zip(actual, expected):
        assert a == e, (a, e)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    cases = {'soak': soak, 'media': media, 'disk': disk, 'upgrade': upgrade, 'microphone': microphone}
    parser.add_argument('case', choices=cases)
    parser.add_argument('--seconds', type=int, default=1800)
    args = parser.parse_args()
    K.SetErrorMode(0x8003)
    checked(api(U, 'SetThreadDpiAwarenessContext', c.c_void_p, c.c_void_p)(-4))
    assert ROOT.resolve() == ROOT and ROOT.is_dir()
    assert BIN.is_relative_to(TARGET)
    folder = Path(tempfile.mkdtemp(prefix=f'{args.case}-', dir=ROOT))
    print(folder, flush=True)
    cases[args.case](folder, args.seconds)


if __name__ == '__main__':
    main()
