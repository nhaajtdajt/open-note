using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using OpenNote.Core;
using OpenNote.Native;
using Path = System.IO.Path;

namespace OpenNote.Views;

/// <summary>Videos and voice recordings in a note.</summary>
internal partial class NoteWindow
{
    static bool IsVideoFile(string file) => ImageStore.VideoExtensions.Contains(Extension(file));
    static string Extension(string file) => Path.GetExtension(file).TrimStart('.').ToLowerInvariant();

    /// <summary>Files a note takes when pasted or dropped.</summary>
    static bool IsAttachable(string file) => PictureExtensions.Contains("." + Extension(file)) || IsVideoFile(file) || Extension(file) == "wav";

    IEnumerable<AttachmentView> Attachments => RichText.Pictures(Editor.Document).Select(c => (AttachmentView)c.Child);

    void StopMedia()
    {
        foreach (var view in Attachments)
            view.Stop();
    }

    /// <summary>
    /// Copies files into the note's data folder and puts them in the text. Videos can be big, so
    /// copying happens in the background, into a ".part" file that only becomes the real one when complete.
    /// </summary>
    async void InsertFiles(List<string> files, TextPointer? dropAt)
    {
        // The place is fixed now: copying takes a while, and what is selected by then must not be replaced.
        if (dropAt is null)
            DeleteSelection();
        var at = dropAt ?? Editor.CaretPosition;
        foreach (var file in files)
        {
            string path;
            try
            {
                if (PictureExtensions.Contains("." + Extension(file)))
                    path = SavePictureFile(_manager.Images, file);
                else
                {
                    if (new FileInfo(file).Length > 50_000_000)
                        ShowNotice(Ui.T("Adding the video…"));
                    path = await Task.Run(() => CopyIn(file));
                }
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or NotSupportedException
                                           or System.Runtime.InteropServices.COMException or FileFormatException)
            {
                ShowNotice(Ui.T("Couldn't add the file: {0}", ex.Message));
                continue;
            }
            if (PresentationSource.FromVisual(this) is null || Note.IsLocked)
                return; // closed or locked while copying: the unused copy is cleaned up at the next start
            at = InsertAt(at, path);
        }
    }

    void DeleteSelection()
    {
        RichText.RemovePictures(Editor, Editor.Selection.Start, Editor.Selection.End);
        Editor.Selection.Text = "";
    }

    /// <summary>Puts an attachment at a place, leaving whatever is selected now as it is in the text; returns where to go on.</summary>
    TextPointer InsertAt(TextPointer at, string path)
    {
        Editor.BeginChange();
        try
        {
            Editor.Selection.Select(at, at);
            InsertPicture(path);
            return Editor.CaretPosition;
        }
        finally
        {
            Editor.EndChange();
        }
    }

    string CopyIn(string file)
    {
        var relative = _manager.Images.NewPath(Extension(file));
        var full = _manager.Images.FullPath(relative)!;
        try
        {
            File.Copy(file, full + ".part");
            File.Move(full + ".part", full);
        }
        catch
        {
            File.Delete(full + ".part");
            throw;
        }
        return relative;
    }

    void ChooseVideo()
    {
        var types = string.Join(';', ImageStore.VideoExtensions.Select(x => "*." + x));
        var dialog = new Microsoft.Win32.OpenFileDialog { Multiselect = true, Filter = $"{Ui.T("Videos")}|{types}" };
        if (!Note.IsLocked && dialog.ShowDialog(this) == true)
            InsertFiles(dialog.FileNames.Where(IsVideoFile).ToList(), null);
    }

    // ---------- Recording: a microphone bar at the bottom of the note ----------

    VoiceRecorder? _recorder;
    string _recordingPath = "";
    TextPointer? _recordAt; // where the recording goes: the caret when it was started
    DispatcherTimer? _recordTick;

    /// <summary>Ctrl+Shift+R: starts recording into this note; again (or ✓) stops and adds it at the caret.</summary>
    void ToggleRecording()
    {
        if (_recorder is not null)
        {
            FinishRecording(keep: true);
            return;
        }
        if (Note.IsLocked)
            return;
        StopMedia(); // don't record what this note is playing
        App.Instance.Speech.Stop();
        try
        {
            _recordingPath = _manager.Images.NewPath("wav");
            _recorder = new VoiceRecorder(_manager.Images.FullPath(_recordingPath)!);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            ShowNotice(Ui.T("Couldn't record: {0}", ex.Message));
            return;
        }
        _recordAt = Editor.Selection.End;
        RecordWave.Clear();
        RecordBar.Visibility = Visibility.Visible;
        Footer.Visibility = Visibility.Collapsed;
        bool dark = Palette.IsDark(Note.Color);
        RecordBar.Background = new SolidColorBrush(dark ? Color.FromArgb(0x40, 0, 0, 0) : Color.FromArgb(0x66, 255, 255, 255));
        if (SystemParameters.ClientAreaAnimation)
            RecordSlide.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(54, 0, TimeSpan.FromMilliseconds(220)) { EasingFunction = EaseOut });
        _recordTick = new DispatcherTimer(DispatcherPriority.Render) { Interval = TimeSpan.FromMilliseconds(50) };
        _recordTick.Tick += (_, _) => ShowLevel();
        _recordTick.Start();
        ShowLevel();
    }

    /// <summary>The time, the last few seconds as moving bars, and a ring around the microphone that follows the voice.</summary>
    void ShowLevel()
    {
        if (_recorder is null)
            return;
        if (_recorder.Failed is { } problem)
        {
            FinishRecording(keep: true);
            ShowNotice(Ui.T("The recording stopped: {0}", problem.Message));
            return;
        }
        double level = Math.Min(1, Math.Sqrt(_recorder.Level) * 1.25);
        RecordTime.Text = AttachmentView.Time(_recorder.Length);
        RecordRing.ScaleX = RecordRing.ScaleY = 1 + 0.42 * level;
        RecordWave.Add(level);
    }

    /// <summary>Stops the microphone; the recording goes into the note, or is thrown away.</summary>
    void FinishRecording(bool keep)
    {
        if (_recorder is not { } recorder)
            return;
        _recorder = null;
        _recordTick?.Stop();
        recorder.Stop();
        RecordBar.Visibility = Visibility.Collapsed;
        Footer.Visibility = Visibility.Visible;
        if (keep && recorder.Length >= TimeSpan.FromMilliseconds(300)) // a slip of the keys isn't a recording
        {
            InsertAt(_recordAt!, _recordingPath);
            return;
        }
        try
        {
            File.Delete(_manager.Images.FullPath(_recordingPath)!);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            // Cleaned up at the next start: no note uses it.
        }
    }

    void RecordCancel_Click(object sender, RoutedEventArgs e) => FinishRecording(keep: false);
    void RecordDone_Click(object sender, RoutedEventArgs e) => FinishRecording(keep: true);
}
