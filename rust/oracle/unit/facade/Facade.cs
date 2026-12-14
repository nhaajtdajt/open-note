using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Reflection;
using System.Text;
using System.Text.Json;
using OpenNote.Core;

namespace OpenNote.Oracle;

/// <summary>
/// The C# app's Core behind functions that take and return plain values, so its answers can be
/// recorded and compared with the Rust port's (core/tests/facade/mod.rs has the same functions).
/// </summary>
public static class Facade
{
    const BindingFlags Private = BindingFlags.NonPublic | BindingFlags.Static;

    static object? Call(Type type, string name, params object?[] args)
    {
        try
        {
            return type.GetMethod(name, Private)!.Invoke(null, args);
        }
        catch (TargetInvocationException ex)
        {
            throw ex.InnerException!;
        }
    }

    static string Num(double d) => d.ToString("R", CultureInfo.InvariantCulture);
    static Language Lang(string code) => Language.Find(code) ?? Language.English;

    // ---------- InlineMarkup ----------

    static string Show(IEnumerable<StyledSpan> spans) => string.Join("\n", spans.Select(s =>
        $"{(s.Bold ? "b" : "")}{(s.Italic ? "i" : "")}{(s.Strike ? "s" : "")} {s.Color} {s.Text}"));

    public static string MarkupParse(string text) => Show(InlineMarkup.Parse(text));

    /// <summary>Writes one span per text; its style's bits: 1 bold, 2 italic, 4 struck through, then the color's number.</summary>
    public static string MarkupWrite(List<string> texts, List<int> styles)
    {
        var spans = texts.Select((t, i) =>
        {
            int style = styles.Count == 0 ? 0 : styles[i % styles.Count] & 63;
            var color = Palette.TextColors.ElementAtOrDefault((style >> 3) - 1)?.Tag;
            return new StyledSpan(t, (style & 1) != 0, (style & 2) != 0, color, (style & 4) != 0);
        }).ToList();
        var text = InlineMarkup.Write(spans);
        return text + "\n" + Show(InlineMarkup.Parse(text));
    }

    public static string MarkupRewrite(string text) => InlineMarkup.Write(InlineMarkup.Parse(text));
    public static string MarkupStrip(string text) => InlineMarkup.Strip(text);
    public static string MarkupFromVersion1(string text) => InlineMarkup.FromVersion1(text);

    // ---------- Checklist, QuickInsert ----------

    static string Show(TextEdit? edit) => edit is { } e ? $"{e.Start} {e.Length} {e.CaretAfter} {e.Replacement}" : "none";

    public static string ChecklistToggle(string text, int caret) => Show(Checklist.Toggle(text, Math.Clamp(caret, 0, text.Length)));
    public static string ChecklistEnter(string text, int caret) => Show(Checklist.ContinueOnEnter(text, Math.Clamp(caret, 0, text.Length)));
    public static bool ChecklistIsBoxAt(string text, int index) => Checklist.IsBoxAt(text, index);
    public static string ChecklistItems(string text) => string.Join(" ", Checklist.Items(text).Select(i => $"{i.Start}-{i.End}{(i.Done ? "x" : "")}"));
    public static string QuickInsertExpand(string text, int caret, string typed) =>
        Show(QuickInsert.TryExpand(text, Math.Clamp(caret, 0, text.Length + 1), typed));

    // ---------- Languages and texts ----------

    public static bool LooksVietnamese(string text) => LanguageHint.LooksVietnamese(text);
    public static string LanguageOf(string text, string native, string learning) => LanguageHint.Guess(text, Lang(native), Lang(learning)).Code;
    public static string LanguageGuess(string display, string format) => Language.Guess(display, format).Code;

    public static string UiText(string language, string english, List<string> args)
    {
        Ui.Use(Lang(language));
        try
        {
            return args.Count == 0 ? Ui.T(english) : Ui.T(english, args.ToArray<object?>());
        }
        catch (FormatException)
        {
            return "bad blanks";
        }
        finally
        {
            Ui.Use(Language.English);
        }
    }

    // ---------- Small things ----------

    public static string Hotkey(string text) => HotkeyGesture.TryParse(text, out var g) ? $"{g.Modifiers} {g.VirtualKey}" : "none";
    public static bool SearchMatches(string text, string query) => NoteSearch.Matches(text, query);
    public static string PaletteOf(string hex) => $"{Palette.ParseRgb(hex)} {(Palette.IsDark(hex) ? "dark" : "light")} {Palette.Strip(hex)} {Palette.Ink(hex)}";

    public static string PaletteMix(int from, int to, double t) =>
        Palette.Mix(((byte)(from >> 16), (byte)(from >> 8), (byte)from), ((byte)(to >> 16), (byte)(to >> 8), (byte)to), double.IsFinite(t) ? t : 0).ToString();

    public static string ImageLine(string line) => ImageStore.IsImageLine(line, out var path) ? ImageStore.Placeholder(path) + " " + path : "none";
    public static string ImageFullPath(string path) => new ImageStore(@"C:\data").FullPath(path) ?? "none";
    public static bool IsFlower(string mark) => NoteMarks.IsFlower(mark);

    public static string SizeNext(int width, int height, int restoreWidth, int restoreHeight)
    {
        static int Size(int n) => Math.Clamp(n, 0, 10_000);
        var restore = restoreWidth > 0 ? new PixelSize(Size(restoreWidth), Size(restoreHeight)) : (PixelSize?)null;
        var (size, remember) = SizeToggle.Next(new(Size(width), Size(height)), restore, new(355, 330));
        return $"{size.Width} {size.Height} {(remember is { } r ? $"{r.Width} {r.Height}" : "none")}";
    }

    /// <summary>A note (x, y, width, height) and the monitors' work areas, four numbers each.</summary>
    public static string OnScreen(List<int> note, List<int> areas, int minVisible, int topInset)
    {
        static PixelRect? Rect(IReadOnlyList<int> n) => n.Count == 4 && Math.Abs((long)n[0]) < 100_000 && Math.Abs((long)n[1]) < 100_000
            && n[2] is > 0 and < 100_000 && n[3] is > 0 and < 100_000 ? new PixelRect(n[0], n[1], n[2], n[3]) : null;
        var all = areas.Chunk(4).Select(Rect).OfType<PixelRect>().ToList();
        if (Rect(note) is not { } r || all.Count == 0)
            return "skipped";
        static string Show(PixelRect r) => $"{r.X} {r.Y} {r.Width} {r.Height}";
        var at = new PixelPoint(r.X, r.Y);
        return $"{Show(ScreenMath.EnsureVisible(r, all, Math.Clamp(minVisible, 0, 500), Math.Clamp(topInset, -10, 500)))}, {Show(ScreenMath.AreaFor(at, all))}";
    }

    static bool Usable(IEnumerable<double> numbers) => numbers.All(n => double.IsFinite(n) && Math.Abs(n) < 1e9);

    static List<MotionSample> Samples(List<double> numbers) => numbers.Chunk(3).Where(n => n.Length == 3).Select(n => new MotionSample(n[0], n[1], (long)n[2])).ToList();

    /// <summary>Where the note was: x, y and the time, three numbers each.</summary>
    public static string ThrowSpeed(List<double> samples, double releaseMs)
    {
        if (!Usable([.. samples, releaseMs]))
            return "skipped";
        var (x, y) = Throw.ReleaseVelocity(Samples(samples), (long)releaseMs);
        return $"{Num(x)} {Num(y)}";
    }

    public static string ShakeTurns(List<double> samples, double minStroke)
    {
        if (!Usable([.. samples, minStroke]))
            return "skipped";
        var detector = new ShakeDetector(minStroke);
        return string.Join(" ", Samples(samples).Select(s => (detector.Feed(s.X, s.Y, s.Ms) ? "turn" : "") + detector.Reversals));
    }

    /// <summary>x, y, speeds and the box's edges, then the steps.</summary>
    public static string FlightPath(List<double> start, List<double> steps)
    {
        if (start.Count != 8 || !Usable([.. start, .. steps]))
            return "skipped";
        var f = new Flight(start[0], start[1], start[2], start[3], start[4], start[5], start[6], start[7]);
        return string.Join("\n", steps.Select(s =>
        {
            var moving = f.Step(Math.Clamp(s, 0, 1));
            return $"{moving} {Num(f.X)} {Num(f.Y)} {Num(f.Vx)} {Num(f.Vy)} {f.Bounces}";
        }));
    }

    // ---------- WaveFile ----------

    static byte[] Bytes(List<int> numbers) => numbers.Select(n => (byte)n).ToArray();

    public static string WaveHeaders(List<int> dataBytes) => string.Join(" ", dataBytes.Select(n => Convert.ToHexString(WaveFile.Header(n))));

    public static string Waveform(List<int> file, int bars)
    {
        try
        {
            var (length, heights) = WaveFile.ReadWaveform(new MemoryStream(Bytes(file)), Math.Clamp(bars, 1, 200));
            return $"{length.Ticks} {string.Join(" ", heights.Select(Num))}";
        }
        catch (Exception ex) when (ex is InvalidDataException or EndOfStreamException)
        {
            return ex is InvalidDataException ? ex.Message : "cut short";
        }
    }

    // ---------- Notes and their files ----------

    static T InFolder<T>(Func<string, T> work)
    {
        var dir = Path.Combine(Path.GetTempPath(), "OpenNoteOracle-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            return work(dir);
        }
        finally
        {
            Directory.Delete(dir, recursive: true);
        }
    }

    /// <summary>The file's own bytes as text: a byte order mark would show.</summary>
    static string Raw(string path) => Encoding.UTF8.GetString(File.ReadAllBytes(path));

    /// <summary>Ids and times made up on the spot, different every run.</summary>
    static string WithoutNew(string json, string input) => string.Join("\r\n", json.Split("\r\n").Select(line =>
    {
        var parts = line.Split("\": \"");
        if (parts.Length != 2)
            return line;
        var value = parts[1].TrimEnd(',', '"');
        bool made = parts[0].TrimStart() switch
        {
            "\"id" => !input.Contains(value, StringComparison.OrdinalIgnoreCase),
            "\"createdUtc" or "\"modifiedUtc" => value.EndsWith('Z') && DateTime.TryParse(value, CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out var time)
                && Math.Abs((DateTime.UtcNow - time).TotalMinutes) < 10,
            _ => false,
        };
        return made ? parts[0] + "\": new" : line;
    }));

    static StoreData? Load(string json) => InFolder(dir =>
    {
        var store = new NoteStore(dir);
        File.WriteAllText(store.FilePath, json);
        var data = store.Load();
        return store.LoadedCleanly ? data : null;
    });

    /// <summary>notes.json after the app has loaded and saved it.</summary>
    public static string NotesFile(string json) => InFolder(dir =>
    {
        if (Load(json) is not { } data)
            return "damaged";
        var store = new NoteStore(dir);
        try
        {
            store.Save(data);
        }
        catch (ArgumentException ex)
        {
            return ex.Message;
        }
        return WithoutNew(Raw(store.FilePath), json);
    });

    /// <summary>The C# app may cut a long name in the middle of an emoji; the port before it.</summary>
    static string WholeCharacters(string name) => char.IsHighSurrogate(name[^1]) ? name[..^1].TrimEnd() : name;

    /// <summary>What lists show for each note, and its other files' names and texts.</summary>
    public static string NoteTexts(string json) => Load(json) is { } data
        ? string.Join("\n=====\n", data.Notes.Select(n => string.Join("\n", n.IsEmpty, n.Title, n.Preview, WholeCharacters(NoteFile.SuggestedName(n)), NoteFile.ToText(n))))
        : "damaged";

    /// <summary>settings.json after the app has loaded and rewritten it, or the message about its mistake.</summary>
    public static string SettingsFile(string json) => InFolder(dir =>
    {
        File.WriteAllText(AppSettings.PathIn(dir), json);
        var settings = AppSettings.Load(dir, out var error);
        if (error is not null)
            return error;
        try
        {
            // The virus scanner may still hold the file just written: that isn't what is compared.
            for (int i = 0; i < 50 && settings.Update(dir, _ => { }) is not null; i++)
                Thread.Sleep(20);
            return settings.Update(dir, _ => { }) ?? Raw(AppSettings.PathIn(dir));
        }
        catch (ArgumentException ex) // an infinite size: the C# app doesn't expect it, the port says it couldn't save
        {
            return Ui.T("settings.json couldn't be saved: {0}", ex.Message);
        }
    });

    /// <summary>The .onote files of a notes.json's notes; every picture is there with these bytes.</summary>
    public static string OnoteWrite(string notesJson, List<int> picture)
    {
        if (Load(notesJson) is not { } data)
            return "damaged";
        return string.Join("\n", data.Notes.Select(n =>
        {
            try
            {
                return Encoding.UTF8.GetString(NoteFile.ToOnote(n, _ => Bytes(picture)));
            }
            catch (ArgumentException ex)
            {
                return ex.Message;
            }
        }));
    }

    public static string OnoteRead(string json)
    {
        var saved = new List<string>();
        try
        {
            var note = NoteFile.FromOnote(Encoding.UTF8.GetBytes(json), (bytes, type) =>
            {
                saved.Add($"{type} {Convert.ToHexString(bytes)}");
                var folder = type is "png" or "jpg" ? "images" : type == "wav" ? "voice" : "videos";
                return $"{folder}/{saved.Count:D32}.{type}";
            });
            var store = JsonSerializer.Serialize(new StoreData { Notes = [note] }, (JsonSerializerOptions)typeof(NoteStore).GetField("JsonOptions", Private)!.GetValue(null)!);
            return string.Join("\n", saved) + "\n" + WithoutNew(store, "");
        }
        catch (InvalidDataException ex)
        {
            return ex.Message;
        }
    }

    /// <summary>A time as the JSON files hold it: what it is read as, and what time that is here.</summary>
    public static string DateText(string text)
    {
        try
        {
            var d = JsonSerializer.Deserialize<DateTime>(JsonSerializer.Serialize(text));
            return $"{JsonSerializer.Serialize(d).Trim('"').Replace("\\u002B", "+")} {d.Ticks} {d.Kind} {d.ToLocalTime().ToString("yyyy-MM-dd HH:mm", CultureInfo.InvariantCulture)}";
        }
        catch (JsonException)
        {
            return "none";
        }
    }

    /// <summary>Tabs of five notes: each operation is a kind, a note, another note or a place.</summary>
    public static string TabsAfter(List<int> operations)
    {
        var data = new StoreData { Notes = Enumerable.Range(1, 5).Select(i => new Note { Id = new Guid(i, 0, 0, new byte[8]), Heading = i.ToString() }).ToList() };
        static int At(int n) => (int)((uint)n % 5);
        var log = new List<string>();
        foreach (var op in operations.Chunk(3).Where(o => o.Length == 3))
        {
            var (note, other) = (data.Notes[At(op[1])], data.Notes[At(op[2])]);
            bool alone = NoteTabs.Tabs(data, note).Count < 2;
            switch ((uint)op[0] % 7)
            {
                case 0 or 1: NoteTabs.Merge(data, note, other); break;
                case 2: NoteTabs.Detach(data, note); break;
                case 3 when !alone: NoteTabs.Move(data, note, At(op[2])); break;
                case 4: NoteTabs.Activate(data, note); break;
                case 5: note.State = note.State == NoteState.Visible ? NoteState.Hidden : NoteState.Visible; break;
                case 6: NoteTabs.Clean(data); break;
            }
            log.Add(string.Join(" ", data.Notes.Select(n => string.Concat(NoteTabs.Tabs(data, n).Select(t => t.Heading)) + "/" + NoteTabs.Front(data, n).Heading))
                + $" {data.Groups.Count}");
        }
        return string.Join("\n", log);
    }

    // ---------- AI ----------

    public static string AiContextOf(string title, string before) => AiContext.Build(title, before);
    public static string AiMessage(string text, string context) => (string)Call(typeof(AiCorrector), "UserMessage", text, context)!;
    public static string AiInstructions(string native, string learning) => (string)Call(typeof(AiCorrector), "BuildInstructions", Lang(native), Lang(learning))!;
    public static string AiExtract(string answer) => (string)Call(typeof(AiCorrector), "ExtractJsonObject", answer)!;
    public static string AiVerdict(string word) => Call(typeof(AiCorrector), "ParseVerdict", word)!.ToString()!;

    static string Show(Correction c) =>
        string.Join("\n", c.Minimal, c.Natural, c.Changes, c.YourMeaning, c.NaturalMeaning, c.Verdict, c.Comment, c.Translated);

    public static string AiParse(bool gemini, string response)
    {
        try
        {
            return Show((Correction)Call(typeof(AiCorrector), "Parse", gemini ? AiProvider.ApiStyle.Gemini : AiProvider.ApiStyle.OpenAiChat, response)!);
        }
        catch (AiException ex)
        {
            return ex.Message;
        }
        catch (ArgumentException) // the same name twice in an object: the C# app doesn't expect it, the port says what it is
        {
            return "unreadable answer";
        }
    }

    /// <summary>Long texts by their ends and a checksum (FNV-1a), so the recording stays small.</summary>
    static string Short(string text)
    {
        if (text.Length <= 800)
            return text;
        ulong sum = Encoding.UTF8.GetBytes(text).Aggregate(0xcbf29ce484222325, (h, b) => unchecked((h ^ b) * 0x100000001b3));
        return $"{text[..200]}…{text[^500..]}…{sum:X16}";
    }

    /// <summary>Two providers (chat, then Gemini) and what the web answers to each request in turn: a status and a body.</summary>
    public static string AiCorrect(List<string> keys, List<string> models, string text, List<int> statuses, string body)
    {
        var web = new FakeWeb(statuses, body);
        var ai = new AiCorrector(
        [
            new AiProvider("Chat", AiProvider.ApiStyle.OpenAiChat, "https://chat.example/v1/", keys, models),
            new AiProvider("Gemini", AiProvider.ApiStyle.Gemini, AiProvider.GeminiUrl, keys, models),
        ], new HttpClient(web), Language.Find("vi"), Language.Find("en"));
        for (int i = 0; i < 2; i++)
        {
            try
            {
                web.Log.Add(Show(ai.CorrectAsync(text, "Title: t").GetAwaiter().GetResult()));
            }
            catch (AiException ex)
            {
                web.Log.Add(ex.Message);
            }
        }
        return string.Join("\n", web.Log);
    }

    sealed class FakeWeb(List<int> statuses, string body) : HttpMessageHandler
    {
        public List<string> Log { get; } = [];
        int _requests;

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancel)
        {
            var headers = string.Join(", ", request.Headers.Select(h => $"{h.Key}: {string.Join("", h.Value)}"));
            Log.Add($"{request.Method} {request.RequestUri!.OriginalString} [{headers}] {Short(request.Content!.ReadAsStringAsync(cancel).Result)}");
            int status = statuses.Count == 0 ? 200 : statuses[_requests++ % statuses.Count];
            if (status is < 200 or > 599)
                throw status % 2 == 0 ? new HttpRequestException("offline") : new TaskCanceledException("timeout");
            return Task.FromResult(new HttpResponseMessage((HttpStatusCode)status) { Content = new StringContent(body, Encoding.UTF8, "application/json") });
        }
    }

    public static List<string> GeminiKeys(string text) => GeminiKeyChecker.ParseKeys(text);
    public static string GeminiMask(string key) => GeminiKeyChecker.Mask(key);

    // ---------- opennote-ai ----------

    public static string AgentText(string text) => AgentCommands.NormalizeText(text);

    /// <summary>Runs a command on the notes of a notes.json, and shows what is left in them.</summary>
    public static string AgentRun(string notesJson, List<string> args, string style, bool allowed)
    {
        if (Load(notesJson) is not { } data)
            return "damaged";
        var host = new FakeHost(data.Notes, new AppSettings { NativeLanguage = "vi", NoteStyle = style, AllowAgents = allowed });
        var (code, output) = AgentCommands.Run(args, @"C:\nowhere", host);
        return $"{code} {output}\n=====\n{host.Settings.NoteStyle}\n" + string.Join("\n", host.List.Select(n => $"{n.Heading} {n.Color} {n.Text}"));
    }

    sealed class FakeHost(List<Note> notes, AppSettings settings) : IAgentNotes
    {
        public List<Note> List => notes;
        public IReadOnlyList<Note> Notes => notes;
        public AppSettings Settings => settings;
        public string? PicturePath(string relativePath) => @"C:\data\" + relativePath.Replace('/', '\\');
        public string SavePicture(string file) => throw new NotSupportedException();

        public Note Create(string heading, string text, string color)
        {
            var note = new Note { Id = new Guid(0x1234, 0, 0, new byte[8]), Heading = heading, Text = text, Color = color };
            notes.Add(note);
            return note;
        }

        public void Append(Note note, string text) => note.Text += "\r\n" + text;

        public string? SaveStyle(string style)
        {
            settings.NoteStyle = style;
            return null;
        }
    }
}
