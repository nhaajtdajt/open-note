using OpenNote.Core;

namespace OpenNote.Tests;

public sealed class WaveFileTests
{
    static MemoryStream Wav(short[] samples, int cutBytes = 0)
    {
        var data = samples.SelectMany(BitConverter.GetBytes).ToArray();
        return new MemoryStream([.. WaveFile.Header(data.Length), .. data[..^cutBytes]]);
    }

    [Fact]
    public void ReadWaveform_GivesLengthAndBars()
    {
        var samples = new short[WaveFile.SampleRate * 2];
        samples[^10] = -16384; // loudest, near the end
        samples[10] = 8192;
        var (length, bars) = WaveFile.ReadWaveform(Wav(samples), 4);
        Assert.Equal(TimeSpan.FromSeconds(2), length);
        Assert.Equal([0.5, 0, 0, 1], bars);
    }

    [Fact]
    public void ReadWaveform_TakesARecordingCutShort_AndSilence()
    {
        Assert.Equal(TimeSpan.FromSeconds(0.5), WaveFile.ReadWaveform(Wav(new short[WaveFile.SampleRate], WaveFile.SampleRate), 8).Length);
        Assert.All(WaveFile.ReadWaveform(Wav(new short[100]), 96).Bars, b => Assert.Equal(0, b));
        Assert.Equal(TimeSpan.Zero, WaveFile.ReadWaveform(Wav([]), 8).Length);
    }

    [Fact]
    public void ReadWaveform_RefusesOtherFiles()
    {
        Assert.Throws<InvalidDataException>(() => WaveFile.ReadWaveform(new MemoryStream("hello"u8.ToArray()), 8));
        Assert.Throws<InvalidDataException>(() => WaveFile.ReadWaveform(new MemoryStream(WaveFile.Header(0)[..36]), 8));
    }
}
