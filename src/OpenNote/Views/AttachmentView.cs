using System.IO;
using System.Windows;
using System.Windows.Media;
using OpenNote.Core;

namespace OpenNote.Views;

/// <summary>
/// Something that sits in the text like one big character: a picture, a video or a voice recording.
/// These are inert content of the editor (it keeps the mouse, so the caret can move around them),
/// so the note passes on clicks and movement, in the view's own coordinates.
/// </summary>
public abstract class AttachmentView : FrameworkElement
{
    /// <summary>Full path of the file. Setting it loads it.</summary>
    public abstract string File { get; set; }

    /// <summary>Width of the note's text area (nothing inside a line of text is told how wide the line is).</summary>
    public abstract double FitWidth { get; set; }

    /// <summary>Part of the selection: drawn with a blue frame.</summary>
    [System.ComponentModel.DesignerSerializationVisibility(System.ComponentModel.DesignerSerializationVisibility.Hidden)] // never copied along
    public abstract bool IsSelected { get; set; }

    /// <summary>Path as stored in the note ("images/….png").</summary>
    public string RelativePath => $"{Path.GetFileName(Path.GetDirectoryName(File))}/{Path.GetFileName(File)}";

    /// <summary>A click; true when it was on a control (play, the timeline…), which then gets <see cref="Drag"/> until the button is up.</summary>
    internal virtual bool Press(Point at) => false;
    internal virtual void Drag(Point at) { }

    /// <summary>The mouse is over it, or left it (null).</summary>
    internal virtual void Hover(Point? at) { }

    /// <summary>Stops playing and lets go of the file (the note is closing, or another tab is shown).</summary>
    internal virtual void Stop() { }

    // ---------- Drawing shared by the video and the recording ----------

    internal static readonly Typeface TextFace = new(new FontFamily("Segoe UI Variable Text, Segoe UI"), FontStyles.Normal, FontWeights.SemiBold, FontStretches.Normal);
    static readonly Typeface IconFace = new(new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"), FontStyles.Normal, FontWeights.Normal, FontStretches.Normal);
    protected const string PlayGlyph = "", PauseGlyph = "", MutedGlyph = "", SoundGlyph = "";
    internal static readonly Brush SelectedBrush = Solid(255, 0x33, 0x88, 0xFF);

    internal static SolidColorBrush Solid(byte a, byte r, byte g, byte b)
    {
        var brush = new SolidColorBrush(Color.FromArgb(a, r, g, b));
        brush.Freeze();
        return brush;
    }

    internal FormattedText Text(string text, double size, Brush brush, bool icon = false) =>
        new(text, System.Globalization.CultureInfo.InvariantCulture, FlowDirection.LeftToRight, icon ? IconFace : TextFace, size, brush, VisualTreeHelper.GetDpi(this).PixelsPerDip);

    /// <summary>Draws text with its middle at a point.</summary>
    protected void DrawCentered(DrawingContext dc, string text, double size, Brush brush, Point middle, bool icon = false)
    {
        var t = Text(text, size, brush, icon);
        dc.DrawText(t, new Point(middle.X - t.Width / 2, middle.Y - t.Height / 2));
    }

    internal static string Time(TimeSpan t) => t.TotalHours >= 1 ? t.ToString(@"h\:mm\:ss") : t.ToString(@"m\:ss");
}

/// <summary>The moving bars of a recording in progress: newest at the right.</summary>
internal sealed class WaveStrip : FrameworkElement
{
    readonly List<double> _levels = [];

    public Brush Fill { get; set; } = Brushes.Red;

    public void Clear() => _levels.Clear();

    /// <param name="level">How loud it is, 0 to 1.</param>
    public void Add(double level)
    {
        _levels.Add(level);
        int fits = Math.Max(1, (int)(ActualWidth / 4.5) + 1);
        if (_levels.Count > fits)
            _levels.RemoveRange(0, _levels.Count - fits);
        InvalidateVisual();
    }

    protected override void OnRender(DrawingContext dc)
    {
        for (int i = 0; i < _levels.Count; i++)
        {
            double h = 2.5 + _levels[i] * (ActualHeight - 4);
            dc.DrawRoundedRectangle(Fill, null, new Rect(ActualWidth - (_levels.Count - i) * 4.5, (ActualHeight - h) / 2, 2.6, h), 1.3, 1.3);
        }
    }
}
