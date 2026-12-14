using System.Buffers.Binary;
using System.IO;

namespace OpenNote.Core;

/// <summary>Voice recordings: 16 kHz mono 16-bit WAV (plays everywhere, about 2 MB a minute).</summary>
public static class WaveFile
{
    public const int SampleRate = 16000, BytesPerSecond = SampleRate * 2, HeaderSize = 44;

    /// <summary>The 44-byte header for <paramref name="dataBytes"/> bytes of samples.</summary>
    public static byte[] Header(int dataBytes)
    {
        var h = new byte[HeaderSize];
        "RIFF"u8.CopyTo(h);
        BinaryPrimitives.WriteInt32LittleEndian(h.AsSpan(4), 36 + dataBytes);
        "WAVEfmt "u8.CopyTo(h.AsSpan(8));
        BinaryPrimitives.WriteInt32LittleEndian(h.AsSpan(16), 16);
        BinaryPrimitives.WriteInt16LittleEndian(h.AsSpan(20), 1); // PCM
        BinaryPrimitives.WriteInt16LittleEndian(h.AsSpan(22), 1); // mono
        BinaryPrimitives.WriteInt32LittleEndian(h.AsSpan(24), SampleRate);
        BinaryPrimitives.WriteInt32LittleEndian(h.AsSpan(28), BytesPerSecond);
        BinaryPrimitives.WriteInt16LittleEndian(h.AsSpan(32), 2);
        BinaryPrimitives.WriteInt16LittleEndian(h.AsSpan(34), 16);
        "data"u8.CopyTo(h.AsSpan(36));
        BinaryPrimitives.WriteInt32LittleEndian(h.AsSpan(40), dataBytes);
        return h;
    }

    /// <summary>The loudest sample in a block of 16-bit samples, 0 to 1.</summary>
    public static double Peak(ReadOnlySpan<byte> samples)
    {
        int max = 0;
        for (int i = 0; i + 1 < samples.Length; i += 2)
            max = Math.Max(max, Math.Abs((int)BinaryPrimitives.ReadInt16LittleEndian(samples[i..])));
        return max / 32768.0;
    }

    /// <summary>
    /// How long a recording lasts and its waveform: <paramref name="bars"/> heights from 0 to 1, the
    /// loudest at 1. Reads 16-bit PCM WAV files (also ones made elsewhere); throws
    /// <see cref="InvalidDataException"/> for anything else.
    /// </summary>
    public static (TimeSpan Length, double[] Bars) ReadWaveform(Stream wav, int bars)
    {
        Span<byte> head = stackalloc byte[12];
        if (wav.ReadAtLeast(head, 12, throwOnEndOfStream: false) < 12 || !head[..4].SequenceEqual("RIFF"u8) || !head[8..].SequenceEqual("WAVE"u8))
            throw new InvalidDataException("Not a WAV file.");
        int bytesPerSecond = 0, blockAlign = 0;
        Span<byte> chunk = stackalloc byte[8];
        Span<byte> format = stackalloc byte[16];
        while (wav.ReadAtLeast(chunk, 8, throwOnEndOfStream: false) == 8)
        {
            long size = BinaryPrimitives.ReadUInt32LittleEndian(chunk[4..]);
            long next = wav.Position + size + (size & 1);
            if (chunk[..4].SequenceEqual("fmt "u8) && size >= 16)
            {
                wav.ReadExactly(format);
                if (BinaryPrimitives.ReadInt16LittleEndian(format[14..]) != 16)
                    throw new InvalidDataException("Not a 16-bit WAV file.");
                bytesPerSecond = BinaryPrimitives.ReadInt32LittleEndian(format[8..]);
                blockAlign = BinaryPrimitives.ReadInt16LittleEndian(format[12..]);
            }
            else if (chunk[..4].SequenceEqual("data"u8) && bytesPerSecond > 0 && blockAlign > 0)
            {
                size = Math.Min(size, wav.Length - wav.Position); // a recording cut short
                var heights = new double[bars];
                var buffer = new byte[Math.Max(blockAlign, (int)Math.Min(size / bars / blockAlign * blockAlign, 1 << 20))];
                long start = wav.Position;
                for (int i = 0; i < bars; i++)
                {
                    long at = size * i / bars / blockAlign * blockAlign;
                    wav.Position = start + at;
                    heights[i] = Peak(buffer.AsSpan(0, wav.ReadAtLeast(buffer, (int)Math.Min(buffer.Length, size - at), throwOnEndOfStream: false)));
                }
                double loudest = Math.Max(heights.Max(), 0.02); // silence stays flat instead of being blown up
                for (int i = 0; i < bars; i++)
                    heights[i] = Math.Min(1, heights[i] / loudest);
                return (TimeSpan.FromSeconds(size / (double)bytesPerSecond), heights);
            }
            wav.Position = Math.Min(next, wav.Length);
        }
        throw new InvalidDataException("No sound in the WAV file.");
    }
}
