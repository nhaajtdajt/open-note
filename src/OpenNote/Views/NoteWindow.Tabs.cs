using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using OpenNote.Core;
using OpenNote.Native;

namespace OpenNote.Views;

/// <summary>
/// Notes put together in one window. Every tab is a whole note with its own window; only the front
/// one shows, with the tabs of all of them in its header. A tab wears its note's paper color and
/// mark (star or flower), so nothing is mixed into one.
/// <para>
/// Drop a note on the top of another and hold for a moment: that note swells to say it will take it,
/// and letting go sucks the dragged one in. Drag a tab out of the strip to make it a note on its own.
/// </para>
/// </summary>
internal partial class NoteWindow
{
    const double TabMin = 52, TabMax = 150, Grip = 20; // Grip: header always left free to grab the window
    const double ActiveShare = 1.6;                    // the front tab shows more of its title
    const int DwellMs = 180, AbsorbMs = 230;

    string _tabsShown = "";
    bool Grouped => _tabsShown.Length > 0;

    // ---------- The strip ----------

    /// <summary>Redraws the tabs when something they show has changed.</summary>
    internal void UpdateTabs()
    {
        var tabs = _manager.Tabs(Note);
        bool grouped = tabs.Count > 1;
        double room = Header.ActualWidth - 11 - 26 - Grip; // 26: the menu button
        double width = Math.Floor(Math.Clamp(room / (tabs.Count - 1 + ActiveShare), TabMin, TabMax));
        double front = Math.Floor(Math.Clamp(room - width * (tabs.Count - 1), width, TabMax));
        var state = !grouped ? "" : $"{width}|{front}|{Note.FontSize}|{Note.Font}|" + string.Join('|', tabs.Select(n => $"{n.Id}{TabTitle(n)}{n.IsImportant}{n.Mark}{n.Color}{n.IsLocked}"));
        if (state == _tabsShown)
            return;
        _tabsShown = state;
        TabScroll.Visibility = grouped ? Visibility.Visible : Visibility.Collapsed;
        TitleText.Visibility = grouped ? Visibility.Collapsed : TitleEditor.IsVisible ? Visibility.Hidden : Visibility.Visible;
        StarButton.Visibility = PinButton.Visibility = CloseButton.Visibility = grouped ? Visibility.Collapsed : Visibility.Visible;
        StarRoom.Width = grouped ? 0 : 19;
        TabStrip.Children.Clear();
        ApplyHeader();
        if (!grouped)
            return;
        foreach (var note in tabs)
            TabStrip.Children.Add(MakeTab(note, note == Note ? front : width));
        Dispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Loaded, () => (ActiveTab as FrameworkElement)?.BringIntoView());
    }

    UIElement? ActiveTab => TabStrip.Children.OfType<FrameworkElement>().FirstOrDefault(t => t.Tag == Note);

    static string TabTitle(Note note) => note.Title.Length > 0 ? note.Title : Ui.T("Untitled");

    FrameworkElement MakeTab(Note note, double width)
    {
        bool active = note == Note;
        bool dark = Palette.IsDark(note.Color);
        var ink = Brush(255, Palette.Ink(note.Color));
        // The front tab is the note's own paper, so it runs into the page; the others show theirs, further back.
        var rest = active ? Brush(0xF2, Palette.Mix(Palette.ParseRgb(note.Color), (255, 255, 255), dark ? 0.06 : 0.35)) : Brush(0x9C, Palette.Strip(note.Color));
        var hot = active ? rest : Brush(0xD8, Palette.Strip(note.Color));

        var title = new TextBlock
        {
            Text = (note.IsLocked ? " " : "") + TabTitle(note), Foreground = ink, Opacity = active ? 0.95 : 0.68,
            FontFamily = new FontFamily(TitleText.FontFamily.Source + ", Segoe Fluent Icons, Segoe MDL2 Assets"),
            FontSize = Math.Min(TitleText.FontSize, 12), FontWeight = active ? FontWeights.Bold : FontWeights.Normal,
            TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(7, 0, 1, 0),
        };
        var mark = MarkIcon(note, ink);
        var close = new TextBlock
        {
            Text = "", FontFamily = (FontFamily)FindResource("IconFont"), FontSize = 8, Foreground = ink, Opacity = 0.75,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
        };
        var closeSpot = new Border { Width = 16, Height = 16, CornerRadius = new CornerRadius(4), Background = Brushes.Transparent, Child = close, ToolTip = Ui.T("Close note (Ctrl+W)") };
        closeSpot.MouseEnter += (_, _) => closeSpot.Background = Brush(0x22, Palette.Ink(note.Color));
        closeSpot.MouseLeave += (_, _) => closeSpot.Background = Brushes.Transparent;
        var markSpot = new Border { Width = 17, Height = 20, Background = Brushes.Transparent, Child = mark, ToolTip = Ui.T(note.IsImportant ? "Important. Click to change or remove the mark (Ctrl+Shift+S)" : "Mark as important with a star or a flower (Ctrl+Shift+S)") };

        // Title, then the mark. With the mouse over it the tab also offers its ×.
        var content = new DockPanel { LastChildFill = true };
        DockPanel.SetDock(closeSpot, Dock.Right);
        DockPanel.SetDock(markSpot, Dock.Right);
        closeSpot.Visibility = Visibility.Collapsed;
        closeSpot.Margin = new Thickness(0, 0, 4, 0);
        markSpot.Margin = new Thickness(0, 0, 3, 0);
        markSpot.Visibility = note.IsImportant ? Visibility.Visible : Visibility.Collapsed;
        content.Children.Add(closeSpot);
        content.Children.Add(markSpot);
        content.Children.Add(title);

        var tab = new Border
        {
            Width = width - 2, Margin = new Thickness(0, active ? 4 : 6, 2, 0), CornerRadius = new CornerRadius(9, 9, 0, 0), Background = rest, Child = content, Tag = note,
            ToolTip = active ? null : TabTitle(note),
        };
        tab.MouseEnter += (_, _) =>
        {
            tab.Background = hot;
            closeSpot.Visibility = Visibility.Visible;
            if (active && width >= 88)
                markSpot.Visibility = Visibility.Visible;
            else if (width < 88)
                markSpot.Visibility = Visibility.Collapsed; // a narrow tab swaps its mark for the ×
        };
        tab.MouseLeave += (_, _) =>
        {
            tab.Background = rest;
            closeSpot.Visibility = Visibility.Collapsed;
            markSpot.Visibility = note.IsImportant ? Visibility.Visible : Visibility.Collapsed;
        };
        closeSpot.MouseLeftButtonDown += (_, e) => e.Handled = true;
        closeSpot.MouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            _manager.CloseNote(note);
        };
        markSpot.MouseLeftButtonDown += (_, e) => e.Handled = active;
        markSpot.MouseLeftButtonUp += (_, e) =>
        {
            if (!active)
                return;
            e.Handled = true;
            OpenMarkPicker(markSpot);
        };
        tab.MouseLeftButtonDown += Tab_Down;
        tab.MouseMove += Tab_Move;
        tab.MouseLeftButtonUp += Tab_Up;
        tab.MouseDown += (_, e) =>
        {
            if (e.ChangedButton != MouseButton.Middle)
                return;
            e.Handled = true;
            _manager.CloseNote(note);
        };
        tab.MouseRightButtonUp += (_, e) =>
        {
            e.Handled = true;
            OpenTabMenu(note);
        };
        return tab;
    }

    /// <summary>A note's mark, small: the navy star, a flower, or a faint outline when there is none.</summary>
    UIElement MarkIcon(Note note, Brush ink)
    {
        if (note.IsImportant && NoteMarks.IsFlower(note.Mark))
            return new Image { Source = FlowerPicture(note.Mark), Width = 17, Height = 17, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var navy = Brush(255, Palette.IsDark(note.Color) ? ((byte)0xF4, (byte)0xD3, (byte)0x5E) : ((byte)0x1F, (byte)0x2A, (byte)0x5C));
        return new Path
        {
            Data = StarOutline.Data, Stretch = Stretch.Uniform, Width = 13, Height = 13, Opacity = note.IsImportant ? 1 : 0.5,
            Fill = note.IsImportant ? navy : Brushes.Transparent, Stroke = note.IsImportant ? navy : ink, StrokeThickness = 1.1, StrokeLineJoin = PenLineJoin.Round,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
        };
    }

    void TabScroll_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
    {
        TabScroll.ScrollToHorizontalOffset(TabScroll.HorizontalOffset - e.Delta / 2.0);
        e.Handled = true;
    }

    void OpenTabMenu(Note note)
    {
        var menu = new ContextMenu { PlacementTarget = this, Placement = PlacementMode.MousePoint };
        menu.Items.Add(Item("Take out of the tabs", "", () => _manager.DetachTab(note, null)));
        menu.Items.Add(new Separator());
        menu.Items.Add(Item("Close note", note == Note ? "Ctrl+W" : "", () => _manager.CloseNote(note)));
        menu.Items.Add(Item("Close all tabs", "", () => _manager.CloseAllTabs(note)));
        menu.Items.Add(Item("Archive note", note == Note ? "Ctrl+D" : "", () => _manager.ArchiveNote(note)));
        menu.IsOpen = true;
    }

    /// <summary>Ctrl+Tab and Ctrl+Shift+Tab.</summary>
    bool NextTab(int step)
    {
        var tabs = _manager.Tabs(Note);
        if (tabs.Count < 2)
            return false;
        _manager.ShowTab(tabs[(tabs.IndexOf(Note) + step + tabs.Count) % tabs.Count]);
        return true;
    }

    // ---------- Mouse on a tab: click to switch or rename, drag along the strip to reorder, drag away to take it out ----------

    Point _tabPress;
    bool _tabHeld, _tabMoved;

    void Tab_Down(object sender, MouseButtonEventArgs e)
    {
        e.Handled = true;
        if (TitleEditor.IsVisible)
            EndTitleEdit(commit: true);
        _tabPress = e.GetPosition(TabStrip);
        (_tabHeld, _tabMoved) = (true, false);
        ((UIElement)sender).CaptureMouse();
    }

    void Tab_Move(object sender, MouseEventArgs e)
    {
        var tab = (FrameworkElement)sender;
        if (!_tabHeld || !tab.IsMouseCaptured)
            return;
        var at = e.GetPosition(TabStrip);
        var moved = at - _tabPress;
        if (!_tabMoved && moved.Length < 6)
            return;
        _tabMoved = true;
        var note = (Note)tab.Tag;
        if (at.Y < -16 || at.Y > TabStrip.ActualHeight + 16)
        {
            _tabHeld = false;
            tab.ReleaseMouseCapture();
            _manager.DetachTab(note, Win32.CursorPosition());
            return;
        }
        // The tab follows the mouse; past the middle of a neighbour the two trade places.
        int index = TabStrip.Children.IndexOf(tab), want = PlaceAt(at.X);
        if (want != index)
        {
            double before = tab.TranslatePoint(default, TabStrip).X - (tab.RenderTransform as TranslateTransform)?.X ?? 0;
            TabStrip.Children.RemoveAt(index);
            TabStrip.Children.Insert(want, tab);
            TabStrip.UpdateLayout();
            _manager.MoveTab(note, want);
            tab.CaptureMouse(); // moving it in the strip let go of the mouse
            _tabHeld = true;
            _tabPress.X += tab.TranslatePoint(default, TabStrip).X - ((tab.RenderTransform as TranslateTransform)?.X ?? 0) - before;
        }
        tab.RenderTransform = new TranslateTransform(at.X - _tabPress.X, 0);
    }

    /// <summary>The place in the strip of the tab at this x.</summary>
    int PlaceAt(double x)
    {
        double edge = 0;
        int i = 0;
        foreach (FrameworkElement t in TabStrip.Children)
        {
            edge += t.ActualWidth + t.Margin.Right;
            if (x < edge || i == TabStrip.Children.Count - 1)
                break;
            i++;
        }
        return i;
    }

    /// <summary>Width, in pixels, for this many tabs to show their titles (up to four; more get narrower).</summary>
    internal int WidthForTabs(int count) => (int)((24 + 57 + 78 * Math.Min(count, 4)) * PixelsPerDip);

    void Tab_Up(object sender, MouseButtonEventArgs e)
    {
        var tab = (FrameworkElement)sender;
        bool held = _tabHeld;
        _tabHeld = false;
        tab.ReleaseMouseCapture();
        e.Handled = true;
        if (!held)
            return;
        var note = (Note)tab.Tag;
        if (_tabMoved)
        {
            if (tab.RenderTransform is TranslateTransform { } slide)
                slide.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(0, TimeSpan.FromMilliseconds(140)) { EasingFunction = EaseOut });
            UpdateTabs();
        }
        else if (note == Note)
            ScheduleRename();
        else
            _manager.ShowTab(note);
    }

    // ---------- Switching ----------

    /// <summary>Takes the place of the window that showed the group until now.</summary>
    internal void MoveToSavedPlace()
    {
        if (_placed && Note.Width > 0)
            Win32.SetBounds(_hwnd, new PixelRect(Note.X, Note.Y, Note.Width, Note.Height));
    }

    /// <summary>Another tab comes to the front: finish what only makes sense while this note shows.</summary>
    internal void LeaveFront()
    {
        CommitTitleEdit();
        FinishRecording(keep: true);
        StopMedia();
        Hide();
        FadeTo(DropCover, 0, animate: false);
        Squeeze.BeginAnimation(ScaleTransform.ScaleXProperty, null);
        Squeeze.BeginAnimation(ScaleTransform.ScaleYProperty, null);
        (Squeeze.ScaleX, Squeeze.ScaleY) = (1, 1);
    }

    // ---------- Dropping a note on this one ----------

    ScaleTransform? _stretch;

    /// <summary>Scales everything the window shows, around its middle.</summary>
    ScaleTransform Squeeze
    {
        get
        {
            if (_stretch is null || ((FrameworkElement)Content).RenderTransform != _stretch)
            {
                _stretch = new ScaleTransform(1, 1);
                ((FrameworkElement)Content).RenderTransformOrigin = new Point(0.5, 0.5);
                ((FrameworkElement)Content).RenderTransform = _stretch;
            }
            return _stretch;
        }
    }

    /// <summary>Grows up to 8 DIPs on each side: the window has 12 to spare around the glass.</summary>
    (double X, double Y) Swollen => (1 + Math.Min(0.055, 16 / Math.Max(1, ActualWidth)), 1 + Math.Min(0.055, 16 / Math.Max(1, ActualHeight)));

    void StretchTo(double x, double y, int ms, IEasingFunction ease)
    {
        if (!SystemParameters.ClientAreaAnimation)
            return;
        Squeeze.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(x, TimeSpan.FromMilliseconds(ms)) { EasingFunction = ease });
        Squeeze.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(y, TimeSpan.FromMilliseconds(ms)) { EasingFunction = ease });
    }

    static readonly IEasingFunction Springy = new ElasticEase { EasingMode = EasingMode.EaseOut, Oscillations = 2, Springiness = 5 };

    /// <summary>A note is held over this one: it swells, ready to take it (and shrinks back when the other goes away).</summary>
    internal void Swell(bool on)
    {
        var (x, y) = on ? Swollen : (1, 1);
        StretchTo(x, y, on ? 460 : 180, on ? Springy : EaseOut);
        DropHint.Text = Ui.T("Drop to make it a tab");
        FadeTo(DropCover, on ? 1 : 0, animate: true);
    }

    /// <summary>The front of the group after a drop: fades in over the note that took it, and settles with a small bounce.</summary>
    internal void Land(Action done)
    {
        StopMotion();
        Opacity = 1;
        BeginAnimation(OpacityProperty, null);
        if (!SystemParameters.ClientAreaAnimation)
        {
            done();
            return;
        }
        var (x, y) = Swollen;
        Squeeze.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(x, 1, TimeSpan.FromMilliseconds(520)) { EasingFunction = Springy });
        Squeeze.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(y, 1, TimeSpan.FromMilliseconds(520)) { EasingFunction = Springy });
        var root = (UIElement)Content;
        var fade = new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(130));
        fade.Completed += (_, _) =>
        {
            root.BeginAnimation(OpacityProperty, null);
            root.Opacity = 1;
            done();
        };
        root.BeginAnimation(OpacityProperty, fade);
    }

    /// <summary>Pops out as a note of its own.</summary>
    internal void PopOut() =>
        Dispatcher.BeginInvoke(() =>
        {
            if (!SystemParameters.ClientAreaAnimation)
                return;
            Squeeze.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.9, 1, TimeSpan.FromMilliseconds(380)) { EasingFunction = Springy });
            Squeeze.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.9, 1, TimeSpan.FromMilliseconds(380)) { EasingFunction = Springy });
        });

    /// <summary>Goes on as a drag of this window (its tab was just pulled out and the button is still down).</summary>
    internal void CarryOn() =>
        Dispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Input, () =>
        {
            if (Mouse.LeftButton == MouseButtonState.Pressed)
                DragHeader();
        });

    NoteWindow? _dropOn;
    bool _dropHot;
    long _dropSince, _absorbStart;
    PixelRect _absorbFrom;
    PixelPoint _absorbTo;

    /// <summary>Looks for a note under the mouse while this one is dragged. Held there for a moment, it offers to take it.</summary>
    void TrackDrop()
    {
        if (!_carrying)
            return;
        var cursor = Win32.CursorPosition();
        bool far = Math.Max(Math.Abs(cursor.X - _dragFrom.X), Math.Abs(cursor.Y - _dragFrom.Y)) >= BinAfterDip * PixelsPerDip;
        var under = far && !_binHot ? _manager.NoteUnder(this, _hwnd, cursor) : null;
        long now = Clock.ElapsedMilliseconds;
        if (under != _dropOn)
        {
            ClearDrop();
            (_dropOn, _dropSince) = (under, now);
        }
        if (_dropOn is null || _dropHot || now - _dropSince < DwellMs)
            return;
        _dropHot = true;
        _dropOn.Swell(true);
        StretchTo(0.9, 0.9, 200, EaseOut); // the carried note draws in, ready to go
        FadeTo(0.8, 160);
    }

    void ClearDrop()
    {
        if (_dropHot)
        {
            _dropOn?.Swell(false);
            StretchTo(1, 1, 200, EaseOut);
            FadeTo(1, 160);
        }
        (_dropOn, _dropHot) = (null, false);
    }

    /// <summary>True when the mouse is over the part of this note that takes other notes: its top.</summary>
    internal bool TakesDropAt(PixelPoint cursor)
    {
        if (!IsVisible || _flying || Win32.GetBounds(_hwnd) is not { } b)
            return false;
        int inset = ShadowInset, height = Math.Min(b.Height - 2 * inset, (int)(84 * PixelsPerDip));
        return new PixelRect(b.X + inset, b.Y + inset, b.Width - 2 * inset, height).Contains(cursor);
    }

    internal nint Handle => _hwnd;

    /// <summary>Where a new tab will sit: what a dropped note is drawn into.</summary>
    PixelPoint TabPoint()
    {
        var b = Win32.GetBounds(_hwnd) ?? default;
        double x = Grouped ? Math.Min(Header.ActualWidth - 60, (TabStrip.Children.Count + 0.5) * TabMin) : Header.ActualWidth * 0.55;
        return new PixelPoint(b.X + (int)((12 + x) * PixelsPerDip), b.Y + (int)((12 + 17) * PixelsPerDip));
    }

    /// <summary>Let go over a note that swelled: this one is sucked into it and becomes its front tab.</summary>
    void Absorb(NoteWindow into)
    {
        (_dropOn, _dropHot) = (null, false);
        if (!SystemParameters.ClientAreaAnimation || Win32.GetBounds(_hwnd) is not { } from)
        {
            _manager.MergeNotes(Note, into.Note);
            return;
        }
        (_absorbFrom, _absorbTo, _absorbInto, _absorbStart) = (from, into.TabPoint(), into, Clock.ElapsedMilliseconds);
        _fadeVersion++;
        BeginAnimation(OpacityProperty, null);
        Opacity = 0.8;
        Squeeze.BeginAnimation(ScaleTransform.ScaleXProperty, null);
        Squeeze.BeginAnimation(ScaleTransform.ScaleYProperty, null);
        _swallowing = true; // a grab in these few frames can't stop it
        CompositionTarget.Rendering += AbsorbFrame;
    }

    NoteWindow? _absorbInto;

    void AbsorbFrame(object? sender, EventArgs e)
    {
        double t = Math.Min(1, (Clock.ElapsedMilliseconds - _absorbStart) / (double)AbsorbMs);
        double pull = t * t * (2 - t), squeeze = 0.9 - 0.82 * pull; // gathers speed, then arrives without a jolt
        double cx = _absorbFrom.X + _absorbFrom.Width / 2.0, cy = _absorbFrom.Y + _absorbFrom.Height / 2.0;
        cx += (_absorbTo.X - cx) * pull;
        cy += (_absorbTo.Y - cy) * pull;
        Win32.SetBounds(_hwnd, _absorbFrom with { X = (int)(cx - _absorbFrom.Width / 2.0), Y = (int)(cy - _absorbFrom.Height / 2.0) }, moveOnly: true);
        (Squeeze.ScaleX, Squeeze.ScaleY) = (squeeze, squeeze * (1 - 0.35 * pull)); // flattens a little, as if through a slot
        Opacity = 0.8 - 0.5 * pull;
        if (t < 1)
            return;
        CompositionTarget.Rendering -= AbsorbFrame;
        _swallowing = false;
        var into = _absorbInto!;
        _absorbInto = null;
        (Squeeze.ScaleX, Squeeze.ScaleY) = (1, 1);
        if (into.IsVisible)
            _manager.MergeNotes(Note, into.Note);
        else
            Opacity = 1;
    }

    /// <summary>"Put into another note": the notes on the desktop this one can join.</summary>
    MenuItem JoinMenu()
    {
        var menu = new MenuItem { Header = Ui.T("Put into another note as a tab") };
        foreach (var other in _manager.JoinableFor(Note))
        {
            var item = new MenuItem
            {
                Header = new TextBlock { Text = TabTitle(other), MaxWidth = 220, TextTrimming = TextTrimming.CharacterEllipsis }, // not read as an access key
                Icon = new Border { Width = 12, Height = 12, CornerRadius = new CornerRadius(3), Background = Brush(255, Palette.Strip(other.Color)) },
            };
            item.Click += (_, _) => _manager.MergeNotes(Note, other);
            menu.Items.Add(item);
        }
        menu.IsEnabled = menu.Items.Count > 0;
        return menu;
    }
}
