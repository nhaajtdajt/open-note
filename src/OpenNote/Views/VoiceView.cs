using System.IO;
using System.Windows;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Threading;
using OpenNote.Core;

namespace OpenNote.Views;

/// <summary>
/// A voice recording in a note: a round play button, its waveform (click or drag to jump), the time,
/// and the speed. Drawn in the note's own ink, so it suits every paper color.
/// </summary>
public sealed class VoiceView : AttachmentView
{
    const double Height0 = 48, Button = 17, BarStep = 4.5, BarWidth = 2.6, Right = 74;
    static readonly double[] Speeds = [1, 1.5, 2];
    static readonly Pen SelectedFrame = VideoView.FrozenPen(SelectedBrush, 2);

    readonly DispatcherTimer _tick = new() { Interval = TimeSpan.FromMilliseconds(50) };
    string _file = "", _problem = "";
    double _fit = double.PositiveInfinity, _wantedSpeed = 1;
    bool _selected, _playing, _seeking;
    double[] _bars = [];
    TimeSpan _length, _position;
    MediaPlayer? _player;

    public VoiceView()
    {
        HorizontalAlignment = HorizontalAlignment.Left;
        Margin = new Thickness(0, 3, 0, 3);
        _tick.Tick += (_, _) =>
        {
            if (_player is not null)
                _position = _player.Position;
            InvalidateVisual();
        };
        IsVisibleChanged += (_, _) =>
        {
            if (!IsVisible && _playing)
                Toggle();
        };
    }

    public override string File
    {
        get => _file;
        set
        {
            if (_file == value)
                return;
            _file = value;
            Load();
        }
    }

    public override double FitWidth
    {
        get => _fit;
        set
        {
            if (Math.Abs(value - _fit) < 0.5)
                return;
            _fit = value;
            InvalidateMeasure();
        }
    }

    public override bool IsSelected
    {
        get => _selected;
        set
        {
            _selected = value;
            InvalidateVisual();
        }
    }

    async void Load()
    {
        var file = _file;
        try
        {
            var (length, bars) = await Task.Run(() =>
            {
                using var stream = System.IO.File.OpenRead(file);
                return WaveFile.ReadWaveform(stream, 96);
            });
            if (file == _file)
                (_length, _bars) = (length, bars);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ArgumentException or InvalidDataException)
        {
            _problem = ex is FileNotFoundException or DirectoryNotFoundException or ArgumentException ? Ui.T("[recording not found]") : Ui.T("[recording can't be played]");
        }
        InvalidateVisual();
    }

    // ---------- Playing ----------

    void Toggle()
    {
        if (_problem.Length > 0)
            return;
        if (_player is null)
        {
            _player = new MediaPlayer();
            _player.MediaEnded += (_, _) =>
            {
                Stop();
                _position = default;
                InvalidateVisual();
            };
            _player.MediaFailed += (_, _) =>
            {
                Stop();
                _problem = Ui.T("[recording can't be played]");
                InvalidateVisual();
            };
            _player.MediaOpened += (_, _) =>
            {
                if (_position > TimeSpan.Zero && _player is not null)
                    _player.Position = _position;
            };
            _player.Open(new Uri(_file));
            _player.SpeedRatio = _wantedSpeed;
        }
        _playing = !_playing;
        if (_playing)
        {
            _player.Play();
            _tick.Start();
        }
        else
        {
            _player.Pause();
            _tick.Stop();
        }
        InvalidateVisual();
    }

    internal override void Stop()
    {
        _tick.Stop();
        _player?.Close();
        _player = null;
        _playing = false;
        InvalidateVisual();
    }

    // ---------- Mouse ----------

    double WaveLeft => Button * 2 + 18;
    double WaveRight => Math.Max(WaveLeft + 10, ActualWidth - Right);

    internal override bool Press(Point at)
    {
        _seeking = false;
        if (_problem.Length > 0)
            return false;
        if (at.X < WaveLeft - 4)
            Toggle();
        else if (at.X > ActualWidth - 34)
        {
            _wantedSpeed = Speeds[(Array.IndexOf(Speeds, _wantedSpeed) + 1) % Speeds.Length];
            if (_player is not null)
                _player.SpeedRatio = _wantedSpeed;
            InvalidateVisual();
        }
        else
        {
            _seeking = true;
            Drag(at);
        }
        return true;
    }

    internal override void Drag(Point at)
    {
        if (!_seeking)
            return;
        _position = _length * Math.Clamp((at.X - WaveLeft) / (WaveRight - WaveLeft), 0, 1);
        if (_player is not null)
            _player.Position = _position;
        InvalidateVisual();
    }

    // ---------- Layout and drawing ----------

    protected override Size MeasureOverride(Size constraint) =>
        new(Math.Max(130, Math.Min(Math.Min(constraint.Width, FitWidth), 360)), Height0);

    protected override void OnRender(DrawingContext dc)
    {
        var ink = (TextElement.GetForeground(this) as SolidColorBrush)?.Color ?? Colors.Black;
        bool light = ink.R + ink.G + ink.B > 382; // light ink: a dark note
        Brush Ink(byte alpha) => Solid(alpha, ink.R, ink.G, ink.B);
        var area = new Rect(0.5, 0.5, Math.Max(0, ActualWidth - 1), ActualHeight - 1);
        dc.DrawRoundedRectangle(Ink(0x12), _selected ? SelectedFrame : new Pen(Ink(0x22), 1), area, Height0 / 2, Height0 / 2);
        double y = ActualHeight / 2;
        if (_problem.Length > 0)
        {
            DrawCentered(dc, _problem, 12, Ink(0xAA), new Point(ActualWidth / 2, y));
            return;
        }

        var button = new Point(7 + Button, y);
        dc.DrawEllipse(Ink(0xE0), null, button, Button, Button);
        DrawCentered(dc, _playing ? PauseGlyph : PlayGlyph, 13, light ? Brushes.Black : Brushes.White, button + new Vector(_playing ? 0 : 1, 0), icon: true);

        double left = WaveLeft, right = WaveRight;
        int count = Math.Max(1, (int)((right - left) / BarStep));
        double played = _length > TimeSpan.Zero ? _position / _length : 0;
        Brush done = Ink(0xE0), rest = Ink(0x48);
        for (int i = 0; i < count; i++)
        {
            // The loudest of the stored bars this one stands for.
            int a = i * _bars.Length / count, b = Math.Max(a + 1, (i + 1) * _bars.Length / count);
            double height = 3;
            for (int k = a; k < b && k < _bars.Length; k++)
                height = Math.Max(height, _bars[k] * 25);
            dc.DrawRoundedRectangle((i + 0.5) / count <= played ? done : rest, null, new Rect(left + i * BarStep, y - height / 2, BarWidth, height), 1.3, 1.3);
        }

        DrawCentered(dc, Time(_playing || _position > TimeSpan.Zero ? _position : _length), 11.5, Ink(0xC8), new Point(ActualWidth - 54, y));
        var chip = new Rect(ActualWidth - 36, y - 10, 28, 20);
        dc.DrawRoundedRectangle(Ink(_wantedSpeed > 1 ? (byte)0x30 : (byte)0x16), null, chip, 10, 10);
        DrawCentered(dc, _wantedSpeed.ToString("0.#", System.Globalization.CultureInfo.InvariantCulture) + "×", 10.5, Ink(0xC8), new Point(chip.X + 14, y));
    }
}
