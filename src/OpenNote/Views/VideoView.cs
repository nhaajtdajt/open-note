using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using OpenNote.Core;
using OpenNote.Native;

namespace OpenNote.Views;

/// <summary>
/// A video in a note: a still frame with a play button, playing in place when clicked, with a
/// timeline, the time and a mute button while the mouse is over it. At rest it is only a picture;
/// the player exists only while it is used.
/// </summary>
public sealed class VideoView : AttachmentView
{
    const double Radius = 8, MaxHeight0 = 420, Bar = 34;
    static readonly Brush Back = Solid(255, 0x18, 0x18, 0x1A), Disc = Solid(0xC8, 0x14, 0x14, 0x16), Track = Solid(0x66, 255, 255, 255);
    static readonly Brush Shade = MakeShade();
    static readonly Pen Frame = FrozenPen(Solid(0x26, 0, 0, 0), 1), SelectedFrame = FrozenPen(SelectedBrush, 2);

    readonly DispatcherTimer _tick = new() { Interval = TimeSpan.FromMilliseconds(100) };
    string _file = "", _problem = "";
    double _fit = double.PositiveInfinity, _aspect = 16 / 9.0;
    bool _selected, _playing, _muted, _hover, _opened;
    BitmapSource? _still;
    MediaPlayer? _player;
    TimeSpan _length;

    public VideoView()
    {
        HorizontalAlignment = HorizontalAlignment.Left;
        Margin = new Thickness(0, 3, 0, 3);
        _tick.Tick += (_, _) => InvalidateVisual();
        IsVisibleChanged += (_, _) =>
        {
            if (!IsVisible && _playing)
                Toggle(); // a hidden note doesn't keep talking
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
        if (!System.IO.File.Exists(_file))
        {
            _problem = Ui.T("[video not found]");
            return;
        }
        var file = _file;
        var (still, length) = await Task.Run(() =>
        {
            try
            {
                return (ShellMedia.Thumbnail(file, 640), ShellMedia.Length(file));
            }
            catch (Exception ex) when (ex is System.Runtime.InteropServices.COMException or IOException or UnauthorizedAccessException or ArgumentException)
            {
                return (null, default); // no still picture: it still plays
            }
        });
        if (file != _file)
            return;
        (_still, _length) = (still, length);
        if (still is { PixelHeight: > 0 })
            _aspect = still.PixelWidth / (double)still.PixelHeight;
        InvalidateMeasure();
        InvalidateVisual();
    }

    // ---------- Playing ----------

    void Toggle()
    {
        if (_problem.Length > 0)
            return;
        if (_player is null)
        {
            _player = new MediaPlayer { IsMuted = _muted };
            _player.MediaOpened += (_, _) =>
            {
                _opened = true;
                if (_player.NaturalDuration.HasTimeSpan)
                    _length = _player.NaturalDuration.TimeSpan;
                if (_player.NaturalVideoHeight > 0)
                    _aspect = _player.NaturalVideoWidth / (double)_player.NaturalVideoHeight;
                InvalidateMeasure();
                InvalidateVisual();
            };
            _player.MediaEnded += (_, _) => Stop(); // back to the still picture
            _player.MediaFailed += (_, _) =>
            {
                Stop();
                _problem = Ui.T("Windows can't play this video here. Double-click to open it.");
                InvalidateVisual();
            };
            _player.Open(new Uri(_file));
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
        _playing = _opened = false;
        InvalidateVisual();
    }

    // ---------- Mouse ----------

    bool _seeking;

    internal override bool Press(Point at)
    {
        _seeking = false;
        if (_problem.Length > 0)
            return false;
        if (_player is not null && at.Y >= ActualHeight - Bar)
        {
            if (at.X >= ActualWidth - 34)
            {
                _player.IsMuted = _muted = !_muted;
                InvalidateVisual();
                return true;
            }
            if (at.X >= TrackLeft - 4)
            {
                _seeking = true;
                Drag(at);
                return true;
            }
        }
        // The disc when it is at rest; anywhere on the picture while it plays.
        if (!_playing && (at - new Point(ActualWidth / 2, ActualHeight / 2)).Length > 34 && at.Y < ActualHeight - Bar)
            return false;
        Toggle();
        return true;
    }

    internal override void Drag(Point at)
    {
        if (!_seeking || _player is null || _length <= TimeSpan.Zero)
            return;
        _player.Position = _length * Math.Clamp((at.X - TrackLeft) / Math.Max(1, TrackRight - TrackLeft), 0, 1);
        InvalidateVisual();
    }

    internal override void Hover(Point? at)
    {
        if (_hover == at is not null)
            return;
        _hover = at is not null;
        InvalidateVisual();
    }

    // ---------- Layout and drawing ----------

    double TrackLeft => 34;
    double TrackRight => ActualWidth - 34 - TimeWidth;
    double TimeWidth => ActualWidth < 190 ? 0 : 84;

    protected override Size MeasureOverride(Size constraint)
    {
        double width = Math.Min(Math.Min(constraint.Width, FitWidth), 960);
        double height = width / _aspect;
        if (height > MaxHeight0)
            (width, height) = (MaxHeight0 * _aspect, MaxHeight0);
        return new Size(width, height);
    }

    protected override void OnRender(DrawingContext dc)
    {
        var area = new Rect(0, 0, ActualWidth, ActualHeight);
        dc.PushClip(new RectangleGeometry(area, Radius, Radius));
        dc.DrawRectangle(Back, null, area);
        if (_player is not null && _opened)
            dc.DrawVideo(_player, area);
        else if (_still is not null)
            dc.DrawImage(_still, area);

        var middle = new Point(area.Width / 2, area.Height / 2);
        if (_problem.Length > 0)
        {
            var t = Text(_problem, 12, Brushes.White);
            t.MaxTextWidth = Math.Max(40, area.Width - 24);
            t.TextAlignment = TextAlignment.Center;
            dc.DrawText(t, new Point(12, middle.Y - t.Height / 2));
        }
        else if (!_playing)
        {
            dc.DrawEllipse(Disc, null, middle, 24, 24);
            DrawCentered(dc, PlayGlyph, 18, Brushes.White, middle + new Vector(1, 0), icon: true);
        }

        if (_player is not null && (_hover || !_playing))
        {
            dc.DrawRectangle(Shade, null, new Rect(0, area.Height - Bar * 1.6, area.Width, Bar * 1.6));
            double y = area.Height - Bar / 2;
            var position = _player.Position;
            DrawCentered(dc, _playing ? PauseGlyph : PlayGlyph, 13, Brushes.White, new Point(18, y), icon: true);
            DrawCentered(dc, _muted ? MutedGlyph : SoundGlyph, 13, Brushes.White, new Point(area.Width - 18, y), icon: true);
            double left = TrackLeft, right = Math.Max(TrackLeft, TrackRight - 8);
            double at = left + (right - left) * (_length > TimeSpan.Zero ? Math.Clamp(position / _length, 0, 1) : 0);
            dc.DrawRoundedRectangle(Track, null, new Rect(left, y - 2, right - left, 4), 2, 2);
            dc.DrawRoundedRectangle(Brushes.White, null, new Rect(left, y - 2, at - left, 4), 2, 2);
            dc.DrawEllipse(Brushes.White, null, new Point(at, y), 5.5, 5.5);
            if (TimeWidth > 0)
                DrawCentered(dc, $"{Time(position)} / {Time(_length)}", 11, Brushes.White, new Point(right + 8 + TimeWidth / 2, y));
        }
        else if (_player is null && _length > TimeSpan.Zero && _problem.Length == 0)
        {
            var t = Text(Time(_length), 11, Brushes.White);
            var chip = new Rect(area.Width - t.Width - 18, area.Height - 26, t.Width + 12, 19);
            dc.DrawRoundedRectangle(Disc, null, chip, 5, 5);
            dc.DrawText(t, new Point(chip.X + 6, chip.Y + (chip.Height - t.Height) / 2));
        }
        dc.Pop();
        area.Inflate(-0.5, -0.5);
        dc.DrawRoundedRectangle(null, _selected ? SelectedFrame : Frame, area, Radius, Radius);
    }

    static Brush MakeShade()
    {
        var brush = new LinearGradientBrush(Color.FromArgb(0, 0, 0, 0), Color.FromArgb(0xB0, 0, 0, 0), 90);
        brush.Freeze();
        return brush;
    }

    internal static Pen FrozenPen(Brush brush, double width)
    {
        var pen = new Pen(brush, width);
        pen.Freeze();
        return pen;
    }
}
