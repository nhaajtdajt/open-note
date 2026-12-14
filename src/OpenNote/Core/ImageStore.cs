using System.IO;
using System.Text.RegularExpressions;

namespace OpenNote.Core;

/// <summary>
/// Pictures, videos and voice recordings in notes. Each is a file in its own subfolder of the data
/// folder, and the note keeps a line like "![image](images/3f2a….png)", "![video](videos/….mp4)" or
/// "![voice](voice/….wav)" where it sits, so notes.json stays small and plain.
/// </summary>
public sealed partial class ImageStore(string dataDirectory)
{
    public const string FolderName = "images", VideoFolder = "videos", VoiceFolder = "voice";

    /// <summary>Video files a note takes (what Windows' own players read).</summary>
    public static readonly string[] VideoExtensions = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv"];

    // Only names this app generates are accepted, so a hand-edited notes.json can't point outside the folder.
    [GeneratedRegex(@"^(images/[0-9a-f]{32}\.(png|jpg)|videos/[0-9a-f]{32}\.(mp4|m4v|mov|webm|mkv|avi|wmv)|voice/[0-9a-f]{32}\.wav)$")]
    private static partial Regex SafePath();

    [GeneratedRegex(@"^!\[(image|video|voice)\]\((?<path>[^)\r\n]+)\)$")]
    private static partial Regex ImageLinePattern();

    // A picture's file name anywhere in a raw file (a backup or a damaged notes.json, read as text).
    [GeneratedRegex(@"(images|videos|voice)/(?<name>[0-9a-f]{32}\.[a-z0-9]{3,4})")]
    private static partial Regex PictureNameInFile();

    public string Folder => Path.Combine(dataDirectory, FolderName);

    public static bool IsVideo(string relativePath) => relativePath.StartsWith(VideoFolder + "/", StringComparison.Ordinal);
    public static bool IsVoice(string relativePath) => relativePath.StartsWith(VoiceFolder + "/", StringComparison.Ordinal);

    /// <summary>The line stored in a note for a picture, a video or a voice recording.</summary>
    public static string Line(string relativePath) =>
        $"![{(IsVideo(relativePath) ? "video" : IsVoice(relativePath) ? "voice" : "image")}]({relativePath})";

    /// <summary>What stands for it in plain text, titles and previews.</summary>
    public static string Placeholder(string relativePath) =>
        IsVideo(relativePath) ? Ui.T("[video]") : IsVoice(relativePath) ? Ui.T("[voice recording]") : Ui.T("[image]");

    /// <summary>True when the whole line is a picture, video or recording written by <see cref="Line"/>.</summary>
    public static bool IsImageLine(string line, out string relativePath)
    {
        relativePath = "";
        // Almost no line is a picture: skip the copy and the regex unless it starts like one.
        if (!line.AsSpan().TrimStart().StartsWith("![", StringComparison.Ordinal))
            return false;
        var match = ImageLinePattern().Match(line.Trim());
        relativePath = match.Success ? match.Groups["path"].Value : "";
        return match.Success && SafePath().IsMatch(relativePath) && Line(relativePath) == line.Trim();
    }

    /// <summary>All pictures a note's text refers to.</summary>
    public static IEnumerable<string> Referenced(string text)
    {
        foreach (var line in text.Split('\n'))
        {
            if (IsImageLine(line, out var path))
                yield return path;
        }
    }

    /// <summary>Absolute path of a stored picture, or null for anything that isn't one of ours.</summary>
    public string? FullPath(string relativePath) =>
        SafePath().IsMatch(relativePath) ? Path.Combine(dataDirectory, relativePath.Replace('/', Path.DirectorySeparatorChar)) : null;

    /// <summary>A new, unused path for a file of this type ("png", "mp4", "wav"…); its folder exists afterwards.</summary>
    public string NewPath(string extension)
    {
        var folder = extension is "png" or "jpg" ? FolderName : extension == "wav" ? VoiceFolder
            : VideoExtensions.Contains(extension) ? VideoFolder
            : throw new ArgumentException($"Files of type \"{extension}\" aren't stored.", nameof(extension));
        Directory.CreateDirectory(Path.Combine(dataDirectory, folder));
        return $"{folder}/{Guid.NewGuid():N}.{extension}";
    }

    /// <summary>Saves a file's bytes ("png", "jpg", "mp4", "wav"…) and returns the path to store in the note.</summary>
    public string Save(byte[] encoded, string extension)
    {
        var relative = NewPath(extension);
        using (var fs = new FileStream(FullPath(relative)!, FileMode.CreateNew, FileAccess.Write, FileShare.None))
        {
            fs.Write(encoded);
            fs.Flush(flushToDisk: true); // on disk before notes.json points at it
        }
        return relative;
    }

    /// <summary>
    /// Deletes pictures no note refers to any more (removed from a note, or the note was deleted).
    /// Run at startup only, after the notes loaded cleanly, never while notes are being edited.
    /// </summary>
    /// <param name="otherFiles">Raw text of notes.json.bak and set-aside damaged notes files: pictures they mention
    /// are kept too, so going back to one of them doesn't lose its pictures.</param>
    public int DeleteUnreferenced(IEnumerable<string> noteTexts, IEnumerable<string?>? otherFiles = null)
    {
        var used = new HashSet<string>(noteTexts.SelectMany(Referenced).Select(p => Path.GetFileName(p)), StringComparer.OrdinalIgnoreCase);
        foreach (var raw in otherFiles ?? [])
        {
            if (raw is null)
                return 0; // one of them can't be read now: keep everything, try again next start
            foreach (Match m in PictureNameInFile().Matches(raw))
                used.Add(m.Groups["name"].Value);
        }
        int deleted = 0;
        var folders = new[] { FolderName, VideoFolder, VoiceFolder }.Select(f => Path.Combine(dataDirectory, f)).Where(Directory.Exists);
        foreach (var file in folders.SelectMany(Directory.EnumerateFiles))
        {
            if (used.Contains(Path.GetFileName(file)))
                continue;
            try
            {
                File.Delete(file);
                deleted++;
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                // In use (e.g. open in a viewer) or read-only; try again next start.
            }
        }
        return deleted;
    }
}
