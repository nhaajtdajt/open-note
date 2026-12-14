using System.IO;
using System.Runtime.InteropServices;
using OpenNote.Core;

namespace OpenNote.Native;

/// <summary>Records the default microphone into a WAV file (Windows' waveIn API), on its own thread.</summary>
internal sealed class VoiceRecorder
{
    const int Buffers = 6, BufferBytes = WaveFile.BytesPerSecond / 20 / 2 * 2; // 50 ms each
    const uint WaveMapper = uint.MaxValue, CallbackEvent = 0x50000, HeaderDone = 1;

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    struct WAVEFORMATEX
    {
        public ushort FormatTag, Channels;
        public uint SamplesPerSec, AvgBytesPerSec;
        public ushort BlockAlign, BitsPerSample, ExtraSize;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct WAVEHDR
    {
        public nint Data;
        public uint BufferLength, BytesRecorded;
        public nint User;
        public uint Flags, Loops;
        public nint Next, Reserved;
    }

    [DllImport("winmm.dll")] static extern uint waveInOpen(out nint handle, uint device, in WAVEFORMATEX format, nint callback, nint instance, uint flags);
    [DllImport("winmm.dll")] static extern uint waveInPrepareHeader(nint handle, nint header, int size);
    [DllImport("winmm.dll")] static extern uint waveInUnprepareHeader(nint handle, nint header, int size);
    [DllImport("winmm.dll")] static extern uint waveInAddBuffer(nint handle, nint header, int size);
    [DllImport("winmm.dll")] static extern uint waveInStart(nint handle);
    [DllImport("winmm.dll")] static extern uint waveInReset(nint handle);
    [DllImport("winmm.dll")] static extern uint waveInClose(nint handle);

    readonly nint _handle;
    readonly FileStream _file;
    readonly AutoResetEvent _ready = new(false);
    readonly Thread _thread;
    volatile bool _stop;
    double _level;
    int _bytes;
    Exception? _failed;

    /// <summary>How loud it is right now, 0 to 1 (for the moving bars).</summary>
    public double Level => Volatile.Read(ref _level);
    public TimeSpan Length => TimeSpan.FromSeconds(Volatile.Read(ref _bytes) / (double)WaveFile.BytesPerSecond);

    /// <summary>Why recording ended by itself (disk full, microphone unplugged), or null while all is well.</summary>
    public Exception? Failed => Volatile.Read(ref _failed);

    /// <summary>Starts recording. Throws <see cref="IOException"/> when there is no microphone or it isn't allowed.</summary>
    public VoiceRecorder(string path)
    {
        var format = new WAVEFORMATEX
        {
            FormatTag = 1, Channels = 1, SamplesPerSec = WaveFile.SampleRate, AvgBytesPerSec = WaveFile.BytesPerSecond, BlockAlign = 2, BitsPerSample = 16,
        };
        if (waveInOpen(out _handle, WaveMapper, format, _ready.SafeWaitHandle.DangerousGetHandle(), 0, CallbackEvent) != 0)
            throw new IOException(Ui.T("no microphone can be used. Plug one in, or allow desktop apps in Windows Settings → Privacy → Microphone."));
        try
        {
            _file = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read);
            _file.Write(WaveFile.Header(0));
        }
        catch
        {
            _file?.Dispose();
            waveInClose(_handle);
            throw;
        }
        _thread = new Thread(Record) { IsBackground = true, Name = "Voice recording" };
        _thread.Start();
    }

    /// <summary>Stops and finishes the file.</summary>
    public void Stop()
    {
        _stop = true;
        _ready.Set();
        _thread.Join();
        _ready.Dispose(); // here, not on the thread: it may have ended by itself before this
    }

    unsafe void Record()
    {
        int size = sizeof(WAVEHDR);
        var headers = new nint[Buffers];
        for (int i = 0; i < Buffers; i++)
        {
            headers[i] = Marshal.AllocHGlobal(size + BufferBytes);
            *(WAVEHDR*)headers[i] = new WAVEHDR { Data = headers[i] + size, BufferLength = BufferBytes };
            waveInPrepareHeader(_handle, headers[i], size);
            waveInAddBuffer(_handle, headers[i], size);
        }
        try
        {
            if (waveInStart(_handle) is not 0 and var error)
                throw new IOException($"waveIn error {error}");
            int next = 0, idle = 0;
            bool stopping = false;
            while (true)
            {
                if (_stop && !stopping)
                {
                    waveInReset(_handle); // microphone off at once; hands back what is in the buffer being filled
                    stopping = true;
                    idle = 0;
                }
                var header = (WAVEHDR*)headers[next];
                if ((Volatile.Read(ref header->Flags) & HeaderDone) == 0)
                {
                    if (stopping)
                        break; // everything recorded has been written
                    if (_ready.WaitOne(500))
                        idle = 0;
                    else if (++idle >= 6)
                        throw new IOException(Ui.T("the microphone stopped."));
                    continue;
                }
                var sound = new ReadOnlySpan<byte>((void*)header->Data, (int)header->BytesRecorded);
                if (sound.Length == 0 && stopping)
                    break;
                _file.Write(sound);
                Volatile.Write(ref _level, WaveFile.Peak(sound));
                Interlocked.Add(ref _bytes, sound.Length);
                header->Flags &= ~HeaderDone;
                if (!stopping)
                    waveInAddBuffer(_handle, headers[next], size);
                else if (++idle > Buffers)
                    break;
                next = (next + 1) % Buffers;
            }
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            Volatile.Write(ref _failed, ex);
        }
        finally
        {
            waveInReset(_handle);
            foreach (var h in headers)
                waveInUnprepareHeader(_handle, h, size);
            waveInClose(_handle);
            foreach (var h in headers)
                Marshal.FreeHGlobal(h);
            try
            {
                _file.Position = 0;
                _file.Write(WaveFile.Header(_bytes));
                _file.Flush(flushToDisk: true);
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                Volatile.Write(ref _failed, ex);
            }
            try
            {
                _file.Dispose(); // tries to write what is left once more
            }
            catch (IOException)
            {
                // Already reported: the disk is full, or the drive is gone.
            }
        }
    }
}
