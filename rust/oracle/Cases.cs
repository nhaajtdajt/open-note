using System.IO;
using System.Text;
using System.Text.Json;

namespace OpenNote.Oracle;

/// <summary>What the facade's functions are asked: edge cases written by hand, then random ones from a seed.</summary>
sealed class Cases(int seed)
{
    readonly Random _random = new(seed);

    public IEnumerable<(string Fn, object[] Args)> All(int count) => ByHand().Concat(Random(count));

    // ---------- By hand ----------

    const string Png = "![image](images/0123456789abcdef0123456789abcdef.png)", Voice = "![voice](voice/0123456789abcdef0123456789abcdef.wav)",
        Video = "![video](videos/0123456789abcdef0123456789abcdef.mp4)";

    static readonly string[] Texts =
    [
        "", " ", "plain line", "Thứ Năm\r\n☐ Gửi CV\r\n☑ Ôn bài\r\n• Mua sữa", "a\r\n\r\n\r\nb\r\n", "tab\there and C:\\Users\\path",
        "**bold** and *italic* and ***both*** 2\\*3", "{red}red **bold**{/} and {blue}*blue*{/}", "{s}gone {red}red{/}{/s} stays\r\n☑ done {s}and struck{/s}",
        "2 * 3 = 6", "* list item", "**unclosed", "a ** b", "{s}open", "{s}{/s}", "{red}{/}", "a * b {/s} {red}", "path\\**x**", "\\\\server\\share ***\\*star\\****",
        "ends with \\", "\\{red}x{/}", "\\\\{red}x{/}", "{red}a{red}b{/}c{/}", "{s}a{s}b{/s}c{/s}", "{red}a{s}b{/}c{/s}", "** a**", "**a **", "**\u00a0a**", "*😀*", "**😀 b** c",
        "今日は*学校*に行きました", "오늘 **학교**에", "我今天去学校", "e\u0301 cafe\u0301", "{RED}x{/}", "{red }x{/}", "****", "*****a*****", "*a**b*", "**a*b**", "\r", "\n", "\r\n", "☑ ", "☐", "☐ x", "•  ", "a ☐ b\r\n☐ c",
        "☑no space", "☐ a\r☑ b\r\r\n• c", Png, Voice, Video, "  " + Png + " ", "x " + Png, Png + "\r\n" + Video + "\r\n" + Voice + "\r\n" + Png,
        "![image](voice/0123456789abcdef0123456789abcdef.wav)", "![image](../../x.png)", "![image](images/0123456789ABCDEF0123456789abcdef.png)", "![image](images/0123456789abcdef0123456789abcdef.gif)",
        "\u3000wide space\u3000", "a\u0085b", "\u200bzero width", "{s}x{/s}\\", "\\\\\\{s}x{/s}", "\u2028line sep", "nul\0in text", "\u007f\u0080\u00ad", "𝒳 math", "family 👨‍👩‍👧 ok",
    ];

    static readonly string[] Dates =
    [
        "2026-11-07T10:52:33.1234567Z", "2026-11-07T10:52:33.12Z", "2026-11-07T10:52:33Z", "2026-11-07T10:52Z", "2026-11-07", "2026-11-07T10:52", "2026-11-07T10:52:33",
        "2026-11-07T10:52:33.12345678Z", "2026-11-07T10:52:33.123456789012345678Z", "2026-11-07T10:52:33.1234567890123456Z", "2026-11-07T10:52:33.12345678901234567Z", "2026-11-07T10:52:33+07:00", "2026-11-07T10:52:33-03:30",
        "2026-11-07T10:52:33+07", "2026-11-07T10:52:33+0700", "2026-11-07 10:52:33", "2026-02-30T00:00:00Z", "2024-02-29T00:00:00Z", "2100-02-29T00:00:00Z", "2026-11-07T24:00:00Z", "2026-11-07T23:59:60Z", "0001-01-01T00:00:00",
        "0001-01-01T00:00:00+07:00", "0001-01-01T00:00:00Z", "9999-12-31T23:59:59.9999999Z", "9999-12-31T23:59:59.9999999-07:00", "", "2026-11-07T10:52:33.Z", "2026-11-07T10:52:33+15:00", "2026-11-07T10:52:33+14:00",
        "2026-11-07T10:52:33+14:01", "2026-11-07T10:52:33,5Z", "2026-11-07T10", "2026-11", "2026-11-07Z", "2026-11-07T10:52:33.0000001Z", "2026-11-07T10:52:33.1-00:00", "1945-06-01T12:00:00Z", "1975-06-13T00:00:00Z", "2026-13-01", "2026-00-10", "2026-11-00",
        "2026-11-07T10:52:33.5", "２０26-11-07", "2026-11-07T10:52:33Zx", "2026-11-07T10:52:33.1234567", "2026-11-07T10:60:00",
    ];

    static readonly string[] Notes =
    [
        """{ "version": 1, "notes": [ { "text": "a {s}b{/s} \\{/s}", "handwriting": true }, { "text": "b", "handwriting": false } ] }""",
        """{ "notes": [ { "id": "3f2a9c1b-0000-4000-8000-0123456789AB", "heading": "Đi chợ", "text": "☐ Mua **sữa**\r\n☐ 😀 + <b> & 'x'", "color": "#C3E4FF", "opacity": 0.6, "fontSize": 18, "font": "Hand", "spellCheck": false, "x": -1500, "y": 40, "width": 300, "height": 280, "restoreWidth": 9, "isLocked": true, "isImportant": true, "mark": "daisy", "state": "Archived", "createdUtc": "2026-11-07T10:52:33.12Z", "modifiedUtc": "2026-11-07T17:52:33+07:00" } ], "focusSet": [ "3f2a9c1b-0000-4000-8000-0123456789ab" ], "groups": [] }""",
        """{ "notes": [ { "id": "00000001-0000-0000-0000-000000000000", "text": null, "heading": null, "color": null, "mark": null }, null, { "id": "00000002-0000-0000-0000-000000000000", "font": 7, "state": -1, "opacity": 1e-5, "fontSize": 1E+2 } ], "focusSet": null, "groups": [ null, { "notes": null }, { "notes": [ "00000001-0000-0000-0000-000000000000", "00000002-0000-0000-0000-000000000000", "00000001-0000-0000-0000-000000000000" ], "active": "00000002-0000-0000-0000-000000000000" }, { "notes": [ "00000002-0000-0000-0000-000000000000", "00000009-0000-0000-0000-000000000000" ] } ], "extra": { "a": [ 1, { } ] } }""",
        """{ "notes": [ { "font": "Mono, Sans", "state": " hidden " }, { "font": "hand," }, { "font": "2", "state": 2 } ] }""", """{ "notes": [ { "font": "FromANewerVersion" } ] }""",
        """{ "notes": [ { "opacity": 1e999 } ] }""", """{ "notes": [ { "x": 1.0 } ] }""", """{ "notes": [ { "x": 3000000000 } ] }""", """{ "notes": [ { "X": 5, "x": 6, "x": -0 } ] }""", """{ "notes": [ { "x": null } ] }""",
        """{ "notes": [ { "text": "\ud83d" } ] }""", """{ "notes": [ { "t\u0065xt": "\ud83d\ude00 \u00e9 \/ \b" } ] }""", """{ "notes": [ { "spellCheck": 1 } ] }""", """{ "notes": [ ], }""", """{ "notes": [ ] } x""", """{ /* c */ "notes": [ ] }""",
        "", "null", "[]", "5", "{}", "garbage", "{ this is not json", "\uFEFF{ \"notes\": [ { \"text\": \"Ghi chú\" } ] }", """{ "version": 99, "notes": [ { "text": "{s}x{/s}" } ] }""", """{ "version": "2" }""", """{ "focusSet": [ null ] }""", """{ "focusSet": [ "x" ] }""",
        """{ "notes": { } }""", """{ "notes": [ 5 ] }""", """{ "version": 2, "notes": [ { "text": "![image](images/0123456789abcdef0123456789abcdef.png)\r\nx" } ] }""",
    ];

    static readonly string[] Settings =
    [
        "{}", "", "null", "{ nope", """{ "allowAgents": false, oops }""", """{ "geminiApiKeys": ["k1"] oops""", """{ "geminiApiKeys": [ "a", "b" ] }""",
        """{ "aiServices": [null, { "baseUrl": "https://x", "models": [null, "m"] }], "geminiApiKeys": [null, "k", " "], "geminiModels": [null] }""",
        """{ "geminiModels": ["gemini-flash-latest", "gemini-flash-lite-latest", "gemini-2.5-flash", "gemini-2.5-flash-lite"] }""", """{ "geminiModels": ["gemini-2.5-flash", "gemini-flash-latest"] }""",
        "{\r\n  // my own shortcut\r\n  \"newNoteHotkey\": \"Win+Shift+N\",\r\n}", "\uFEFF{ \"newNoteHotkey\": \"Win+Shift+N\" }", """{ "newNoteHotkey": null, "noteStyle": null, "openCodeApiKey": null, "openCodeModels": null, "aiServices": null, "geminiApiKeys": null, "geminiModels": null, "defaultColor": null }""",
        """{ "aiServices": [ { "name": null, "baseUrl": null, "apiKey": null, "models": null }, { "name": "x", "name": null, "name": "y" } ] }""", """{ "keepNotesOnTop": "yes" }""", """{ "defaultFont": "comic" }""", """{ "defaultFont": 9 }""", """{ "defaultOpacity": "0.5" }""",
        """{ "aiServices": { } }""", """{ "aiServices": [ 5 ] }""", """{ "aiServices": [ { "models": [ "a", 5 ] } ] }""", """{ "openCodeModels": [ "a" "b" ] }""", """{ "a b": { "noteEffects": 1x } }""", """{ "it's": tru }""", """{ "noteEffects": true ]""",
        "[1]", "{ \"noteStyle\": \"a\tb\" }", """{ "noteStyle": "\x" }""", """{ "noteStyle": "\u12G4" }""", """{ "noteStyle": "\ud800" }""", "{ \"noteStyle\": \"Ngắn gọn.\\nCó giải thích — 😀\" }", "// only a comment", "/* open", "{}//", "{}/", "{} {", "{/", "{//\u2028\n}", "{\"a\"/**/:1}", "{\"a\"", "{\"a\":", "{\"a\":1,", "{\"a\":[1", "{\"a\":-", "{\"a\":1.", "{\"a\":01}", "{\"a\":1e}", "{\"a\":1.5x}", "{\"a\":1",
        string.Concat(Enumerable.Repeat("{\"a\":", 64)) + "1" + new string('}', 64), string.Concat(Enumerable.Repeat("{\"a\":", 65)), "{\"a\":" + new string('[', 64), """{ "defaultOpacity": 1e999 }""", """{ "fadeWhenInactive": null }""",
    ];

    static readonly string[] Onotes =
    [
        "hello", """{"version":1,"text":"x"}""", """{"format":"Open Note","version":99}""", """{"format":"Open Note","version":1,"color":"pink","opacity":5,"fontSize":2,"mark":"nope","width":-3}""",
        """{"format":"Open Note","text":"{s}x{/s}","font":9,"opacity":1e999,"fontSize":-1e999,"color":" #abcdef ","mark":"clover","pictures":null,"spellCheck":true}""", """{"format":"Open Note","version":2,"text":"{s}x{/s}","heading":null,"color":null,"mark":null}""", """{"format":null}""",
        "{\"format\":\"Open Note\",\"version\":2,\"text\":\"" + Png + "\\n" + Voice + "\\n" + Video + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":\"iVBORw0KGgoBAgM=\",\"voice/0123456789abcdef0123456789abcdef.wav\":\"UklGRgAAAABXQVZF\",\"videos/0123456789abcdef0123456789abcdef.mp4\":\"AAAAGGZ0eXBpc29t\",\"../evil.png\":\"iVBORw0KGgoBAgM=\"}}",
        "{\"format\":\"Open Note\",\"version\":1,\"text\":\"" + Png + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":\" /9j/ 4AkJ \"}}", "{\"format\":\"Open Note\",\"version\":1,\"text\":\"" + Png + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":\"/9j/4AkJ=\"}}",
        "{\"format\":\"Open Note\",\"version\":1,\"text\":\"" + Png + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":\"/9j/4B==\"}}", "{\"format\":\"Open Note\",\"version\":1,\"text\":\"" + Png + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":\"/9j/4A=\"}}", "{\"format\":\"Open Note\",\"version\":1,\"text\":\"" + Png + "\",\"pictures\":{\"images/0123456789abcdef0123456789abcdef.png\":null}}",
    ];

    const string Answer = """{"mode":"check","minimal":"I went.","natural":"I went there.","yourMeaning":"Tôi đã đi.","naturalMeaning":"Tôi đã đến đó.","verdict":"unnatural","comment":"Hơi cụt.","changes":"Sửa thì."}""";
    static string GeminiBody(string answer) => JsonSerializer.Serialize(new { candidates = new[] { new { content = new { parts = new object[] { new { text = "thinking", thought = true }, new { text = answer } } } } } });
    static string ChatBody(string answer) => JsonSerializer.Serialize(new { choices = new[] { new { message = new { role = "assistant", content = answer } } } });

    const string TwiceMinimal = "{\"minimal\":\"a\",\"minimal\":\"b\"}"; // ends CorrectAsync with an ArgumentException nothing catches

    static readonly string[] Answers =
    [
        Answer, "", "  ", "I'm sorry, I can't help with that.", "<think>hmm {</think>\n```json\n" + Answer + "\n```", "<think>a</think>x<think>{b}", "{}", "[]", "5", "null", "{\"minimal\":5}", "{\"minimal\":null,\"natural\":\" x \"}", TwiceMinimal,
        "{\"mode\":\"TRANSLATE\",\"minimal\":\"a\",\"verdict\":\"Wrong-Meaning\"}", "{\"minimal\":\"\\ud800\"}", "{\"minimal\":\"a\",}", "}{",
    ];

    static readonly string[] Responses =
    [
        "", "not json", "null", "[]", "{}", "5", """{"candidates":[]}""", """{"candidates":{}}""", """{"candidates":[null]}""", """{"candidates":[{}]}""", """{"candidates":[5]}""", """{"candidates":[{"content":{"parts":[null,{"text":null},{"thought":false,"text":"{\"natural\":\"n\"}"}]}}]}""",
        """{"candidates":[{"content":{"parts":[{"thought":1,"text":"x"}]}}]}""", """{"candidates":[{"content":{"parts":{}}}]}""", """{"candidates":[{"content":{"parts":[{"text":5}]}}]}""", """{"choices":[]}""", """{"choices":[{"message":{"content":5}}]}""", """{"choices":[{"message":null}]}""", """{"choices":{"a":1}}""",
    ];

    static readonly string[] Hotkeys =
    [
        "", "Ctrl+Alt+N", "win + shift + f5", "Ctrl+Space", "Alt+1", "N", "Ctrl+Ctrl+N", "Hyper+N", "Ctrl+F99", "Ctrl+Alt", "ctrl+f05", "ctrl+f 5", "ctrl+F0", "ctrl+f24", "ctrl+f25", "ctrl+f-1", "Control+Windows+pageup", "Ctrl++", "Ctrl+Alt+Shift+/", "Ctrl+`", "Ctrl+é", "Ctrl+Esc", "Ctrl+escape", "+Ctrl++N+", "Alt+[", "\u00a0Alt\u00a0+\u3000x", "Ctrl+F", "Ctrl+ff",
    ];

    static readonly string[][] Commands =
    [
        [], ["help"], ["/?"], ["LIST"], ["list", "--all"], ["list", "--archived"], ["list", "x"], ["search"], ["search", "mua", "SUA"], ["search", "zzz"], ["read"], ["read", "--all"], ["read", "3f2a"], ["read", "3F2A9C1B"], ["read", "di cho"], ["read", "ĐI CHỢ", "3f2a9c1b"], ["read", "nothing"], ["read", "0000"], ["read", "000"],
        ["new"], ["new", "--title", "Kế hoạch", "--text", "- [ ] Gửi CV\n- [x] Ôn bài\n- Họp 9h\n* [X] z\n", "--color", "index-card"], ["new", "a", "b"], ["new", "--title", "x", "--color", "neon"], ["new", "--title"], ["new", "--title", "x", "--bogus"], ["new", "--title", "x", "--file", "missing.txt"], ["new", "--title", "x", "--file", "\\missing.txt"], ["new", "--title", "x", "--file", "C:missing.txt"], ["new", "--title", "x", "--file", "Q:missing.txt"],
        ["new", "--title", "x", "--file", "Q:\\a\\..\\b\\.\\missing.txt."], ["new", "--title", "x", "--file", "../up/missing.txt"], ["new", "--title", "x", "--image", "sub/missing.png"], ["new", "--title", "x", "--file", ""], ["add"], ["add", "3f2a"], ["add", "3f2a", "--text", "- x"], ["add", "Cũ", "--text", "- x"], ["add", "cu", "--text", "* [ ] y"], ["style"], ["style", "--set", " Ngắn gọn.\r\nx "], ["style", "--clear"], ["style", "x"], ["style", "--file", "none"], ["ĐỌC"], ["delete", "abc"], ["--title"], ["-h"], ["--help"],
    ];

    const string AgentNotes = """
        { "notes": [
          { "id": "3f2a9c1b-0000-4000-8000-0123456789ab", "heading": "Đi chợ", "text": "☐ Mua sữa\r\n☐ Mua trứng\r\n![image](images/0123456789abcdef0123456789abcdef.png)", "modifiedUtc": "2026-11-07T10:52:33Z", "isLocked": true },
          { "id": "00001111-0000-4000-8000-0123456789ab", "heading": "", "text": "Task **abc**\n• Hạn", "modifiedUtc": "2026-11-08T10:52:33Z", "isImportant": true },
          { "id": "00002222-0000-4000-8000-0123456789ab", "heading": "Cũ", "text": "đã xong", "state": "Archived", "modifiedUtc": "2026-11-06T23:52:33Z" },
          { "id": "00003333-0000-4000-8000-0123456789ab", "heading": "Closed", "text": "", "state": "Hidden", "modifiedUtc": "2026-11-08T10:52:33Z" } ] }
        """;

    static IEnumerable<(string, object[])> ByHand()
    {
        static (string, object[]) A(string fn, params object[] args) => (fn, args);
        foreach (var t in Texts)
        {
            yield return A("MarkupParse", t);
            yield return A("MarkupRewrite", t);
            yield return A("MarkupStrip", t);
            yield return A("MarkupFromVersion1", t);
            yield return A("ChecklistItems", t);
            foreach (var caret in new[] { 0, 1, 2, t.Length / 2, t.Length })
            {
                yield return A("ChecklistToggle", t, caret);
                yield return A("ChecklistEnter", t, caret);
                yield return A("ChecklistIsBoxAt", t, caret - 1);
            }
            yield return A("QuickInsertExpand", t + "/", t.Length + 1, "-");
            yield return A("LooksVietnamese", t);
            foreach (var (native, learning) in new[] { ("vi", "en"), ("en", "vi"), ("zh", "ja"), ("ja", "zh"), ("ko", "en"), ("es", "fr"), ("en", "ko"), ("ja", "ja") })
                yield return A("LanguageOf", t, native, learning);
            yield return A("ImageLine", t);
            yield return A("AiContextOf", t, t);
            yield return A("AiMessage", t, t);
            yield return A("AgentText", t);
            yield return A("SearchMatches", t, "a b");
            yield return A("SearchMatches", t, "e");
            yield return A("GeminiMask", WithoutEmoji(t));
            yield return A("NoteTexts", JsonSerializer.Serialize(new { notes = new object[] { new { text = t }, new { heading = t, text = "x" } } }));
            yield return A("NotesFile", JsonSerializer.Serialize(new { notes = new[] { new { text = t, heading = t } } }));
            yield return A("OnoteWrite", JsonSerializer.Serialize(new { notes = new[] { new { text = t, heading = t } } }), new List<int> { 1, 2, 3, 250 });
        }
        foreach (var (text, caret, typed) in new[] { ("", 0, "-"), ("a", 1, "-"), ("/", 1, "x"), ("//", 2, "-"), ("/", 1, "->"), ("/", 1, ">"), ("😀/", 3, ">"), ("/", 1, ""), ("/", 2, "-"), ("a /", 3, "😀") })
            yield return A("QuickInsertExpand", text, caret, typed);
        foreach (var (display, format) in new[] { ("vi", "en"), ("en", "vi"), ("ja", "en"), ("en", "en"), ("de", "de"), ("de", "fr"), ("", ""), ("VI", "en") })
            yield return A("LanguageGuess", display, format);
        foreach (var language in Core.Language.All)
        {
            foreach (var english in Core.Translations.English)
                yield return A("UiText", language.Code, english, new List<string>());
            yield return A("UiText", language.Code, "Saved {0} working keys. Check with AI (Ctrl+G) is ready.", new List<string> { "3" });
            yield return A("UiText", language.Code, "nobody translated {0} and {1} and {0}", new List<string> { "this", "{0}" });
            foreach (var learning in Core.Language.All)
                yield return A("AiInstructions", language.Code, learning.Code);
        }
        foreach (var h in Hotkeys)
            yield return A("Hotkey", h);
        foreach (var (text, query) in new[]
        {
            ("Ghi chú họp", "ghi chu"), ("Buy MILK and eggs", "eggs milk"), ("Buy milk", "bread"), ("anything", "  "), ("Đường", "duong"), ("Đường", "đuong"), ("straße", "strasse"), ("co-op", "coop"), ("can't", "cant"), ("ﬁle", "file"), ("İstanbul", "istanbul"),
            ("今日は", "きょう"), ("カタカナ", "かたかな"), ("ｆｕｌｌ", "full"), ("e\u0301", "é"), ("é", "e\u0301"), ("x", "\u0301"), ("a\0b", "ab"), ("a\u00adb", "ab"), ("½", "1/2"), ("²", "2"), ("😀", "😁"), ("ĐÃ XONG", "đã"), ("", "a"), ("æ", "ae"), ("ｶﾞ", "ガ"), ("word\u00a0word", "word word"),
        })
            yield return A("SearchMatches", text, query);
        foreach (var hex in new[] { "#FFF1A6", "#fff1a6", "fff1a6", "##FFD5E2", " #3B3F46 ", "#3A3F47", "", "#12345", "#1234567", "not a color", "# 12345", "#12 345", "#+12345", "#0x1234", "#808080", "#000000", "#FFFFFF", "#8B8B8B", "#8C8C8C", "#１２３４５６" })
            yield return A("PaletteOf", hex);
        yield return A("PaletteMix", 0x0A141E, 0xFFFFFF, 2.0);
        foreach (var path in new[] { "../notes.json", "images/0123456789abcdef0123456789abcdef.png", "videos/0123456789abcdef0123456789abcdef.webm", "voice/0123456789abcdef0123456789abcdef.mp4", "images\\0123456789abcdef0123456789abcdef.png", "" })
            yield return A("ImageFullPath", path);
        foreach (var mark in new[] { "", "daisy", "Daisy", "tulip" })
            yield return A("IsFlower", mark);
        foreach (var (w, h, rw, rh) in new[] { (900, 700, 0, 0), (355, 330, 900, 700), (357, 328, 0, 0), (360, 330, 0, 0), (200, 150, 0, 0) })
            yield return A("SizeNext", w, h, rw, rh);
        foreach (var note in new[] { new[] { 100, 100, 260, 240 }, [100, 1028, 260, 240], [-1200, 300, 260, 240], [400, -150, 260, 240], [1850, 500, 260, 240], [5000, 5000, 4000, 3000], [1700, 900, 260, 240] })
        {
            foreach (var areas in new[] { new[] { 0, 0, 1920, 1040 }, [0, 0, 1920, 1040, -2560, -200, 2560, 1400], [0, 0, 1280, 680] })
            {
                yield return A("OnScreen", note.ToList(), areas.ToList(), 48, 0);
                yield return A("OnScreen", note.ToList(), areas.ToList(), 48, 12);
            }
        }
        yield return A("WaveHeader", 0);
        yield return A("WaveHeader", 123456789);
        yield return A("WaveHeader", int.MaxValue);
        foreach (var d in Dates)
        {
            yield return A("DateText", d);
            yield return A("NotesFile", JsonSerializer.Serialize(new { notes = new[] { new { createdUtc = d, modifiedUtc = d } } }));
        }
        foreach (var n in Notes)
        {
            yield return A("NotesFile", n);
            yield return A("NoteTexts", n);
            yield return A("OnoteWrite", n, new List<int> { 0x89, 0x50 });
        }
        foreach (var s in Settings)
            yield return A("SettingsFile", s);
        foreach (var o in Onotes)
            yield return A("OnoteRead", o);
        foreach (var answer in Answers)
        {
            yield return A("AiExtract", answer);
            yield return A("AiParse", true, GeminiBody(answer));
            yield return A("AiParse", false, ChatBody(answer));
            if (answer != TwiceMinimal)
                yield return A("AiCorrect", new List<string> { "k1", "k2" }, new List<string> { "m" }, "i go <b> & 'x' — 😀\r\nhôm nay", new List<int> { 200 }, ChatBody(answer));
        }
        foreach (var r in Responses)
        {
            yield return A("AiParse", true, r);
            yield return A("AiParse", false, r);
        }
        foreach (var statuses in new[] { new[] { 429 }, [401, 403], [503], [0], [1], [429, 200], [503, 0, 200], [404, 1, 429], [0, 1], [201] })
            yield return A("AiCorrect", new List<string> { " k1 ", "", "k2", "k3" }, new List<string> { "main", " ", "lite/é x" }, "i go", statuses.ToList(), GeminiBody(Answer));
        foreach (var key in new[] { "bad\"kéy\nsecret", "a,b", "a b", "a;b", "\"quoted\"", "\"open", "a=b", "(x)", "ké", "a\tb", "a\0b", "a\rb", ",", "a,", "\u00a0x", "😀", "x y=\"z\"", "\\" })
            yield return A("AiCorrect", new List<string> { key, "good" }, new List<string> { "m" }, "t", new List<int> { 200 }, ChatBody(Answer));
        foreach (var word in new[] { "good", "Unnatural", "errors", "wrong meaning", "wrong_meaning", "???", "", " CORRECT ", "wrongMeaning", "İ", "Error", "GOOD\u00a0" })
            yield return A("AiVerdict", word);
        foreach (var keys in new[]
        {
            "AIzaSyA-1111111111111111111111111111111\r\nGEMINI_API_KEY_2=AQ.Ab8RN6-2222222222222222222222222222222\r\n\"AIzaSyA-1111111111111111111111111111111\",  short", "   \r\n ", "X='12345678901234567890'", "A=B=12345678901234567890", "\"'12345678901234567890'\"", "1234567890123456789", "😀😀😀😀😀😀😀😀😀😀",
        })
        {
            yield return A("GeminiKeys", keys);
            yield return A("GeminiMask", keys);
        }
        foreach (var command in Commands)
        {
            yield return A("AgentRun", AgentNotes, command.ToList(), "", true);
            yield return A("AgentRun", AgentNotes, command.ToList(), " Mỗi ý ngắn. ", false);
        }
        foreach (var t in new[] { "- \u00ad[ ] x", "\u00ad- x", "-\u00a0x", "–  x", "- \u0301x", "-", "- ", "* ", "*  x", "- [ ]", "- [ ] ", "-\tx", "‐ x", "− x", "--  x", "\t- x", "- [X] y", "＊ x", "\u200b- x" })
            yield return A("AgentText", t);
        foreach (var x in new[] { "--", "—", "––", "-\u00ad-", "\u00ad--x", "‐‐", "-", "---", "−−" })
            yield return A("AgentRun", AgentNotes, new List<string> { "search", x }, "", true);
    }

    // ---------- At random ----------

    static readonly string[] Pieces =
    [
        "*", "**", "***", "\\", "\\\\", "{red}", "{blue}", "{purple}", "{/}", "{s}", "{/s}", "{", "}", "{pink}", " ", "  ", "\r\n", "\n", "\r", "☐ ", "☑ ", "• ", "/", "-", "a", "b", "word", "Đi chợ", "ghi chú", "học", "café", "résumé", "今日", "は", "学校", "오늘", "한국", "😀", "👨‍👩‍👧", "e\u0301", "\u00a0", "\t",
        "\"", "'", "<", "&", "+", "C:\\Users", "2*3", "\\*", "\\{red}", Png, Video, Voice, "- [ ] ", "- [x] ", "* ", "- ", "# ", "\u3000", "ß", "İ", "\u0000", "\u001b", "\ufffd", "𝒳", ".", ":", "?",
    ];

    string Text(int most = 14) => string.Concat(Enumerable.Range(0, _random.Next(most)).Select(_ => Pick(Pieces)));
    T Pick<T>(IReadOnlyList<T> list) => list[_random.Next(list.Count)];
    /// <summary>C# may cut an emoji in two, which the port's text can't hold.</summary>
    static string WithoutEmoji(string text) => string.Concat(text.Where(c => !char.IsSurrogate(c)));

    string Code() => Pick(Core.Language.All).Code;
    List<double> Doubles(int count, double size) => Enumerable.Range(0, count).Select(_ => Math.Round((_random.NextDouble() - 0.5) * size, _random.Next(4))).ToList();

    /// <summary>A steady pace with some pauses, as the mouse gives.</summary>
    List<double> Path()
    {
        var path = new List<double>();
        double x = 0, y = 0, ms = 0, dx = _random.Next(-40, 40), dy = _random.Next(-40, 40);
        for (int i = _random.Next(60); i > 0; i--)
        {
            if (_random.Next(7) == 0)
                (dx, dy) = (-dx, -dy * _random.NextDouble());
            path.AddRange([x += dx, y += dy, ms += _random.Next(20) == 0 ? _random.Next(400) : _random.Next(8, 30)]);
        }
        return path;
    }

    /// <summary>A file with a few characters changed, dropped or added.</summary>
    string Damage(string text)
    {
        const string odd = "{}[],:\"\\/*-+.0129eEtfnux \n\t\r'é";
        var sb = new StringBuilder(text);
        for (int i = _random.Next(3); i >= 0 && sb.Length > 0; i--)
        {
            int at = _random.Next(sb.Length);
            if (char.IsSurrogate(sb[at]))
                continue;
            switch (_random.Next(4))
            {
                case 0: sb[at] = odd[_random.Next(odd.Length)]; break;
                case 1: sb.Insert(at, odd[_random.Next(odd.Length)]); break;
                case 2: sb.Remove(at, 1); break;
                case 3 when !char.IsSurrogate(sb[^1]): sb.Length = at; break;
            }
        }
        return sb.Length > 0 && char.IsHighSurrogate(sb[^1]) ? sb.ToString(0, sb.Length - 1) : sb.ToString();
    }

    object? Json(int kind) => kind switch
    {
        0 => _random.Next(-3000, 3000),
        1 => Math.Round(_random.NextDouble() * Math.Pow(10, _random.Next(-8, 15)), _random.Next(6)), // past 1E15 .NET and Rust round a last digit 5 differently
        2 => _random.Next(2) == 0,
        3 => Text(5),
        4 => null,
        5 => Pick(Dates),
        6 => Pick(["Mono", "sans", "HAND", "Visible", "Hidden", "archived", "1", "Sans,Hand"]),
        _ => Pick(["#C3E4FF", "pink", "", "daisy", "clover"]),
    };

    static readonly string[] NoteNumbers = ["x", "y", "width", "height", "restoreWidth", "restoreHeight"], NoteFlags = ["isLocked", "isImportant"], NoteStrings = ["heading", "text", "color", "mark"];

    string NotesJson()
    {
        var ids = Enumerable.Range(0, 5).Select(i => new Guid(_random.Next(), 1, 2, [1, 2, 3, 4, 5, 6, 7, (byte)i])).ToList();
        Dictionary<string, object?> Note(Guid id)
        {
            var n = new Dictionary<string, object?> { ["id"] = id, ["text"] = Text(), ["createdUtc"] = "2026-01-02T03:04:05.6Z", ["modifiedUtc"] = $"2026-0{_random.Next(1, 9)}-02T03:04:05Z" };
            for (int i = _random.Next(8); i > 0; i--)
            {
                switch (_random.Next(9))
                {
                    case 0: n[Pick(NoteNumbers)] = Json(0); break;
                    case 1: n[Pick(["opacity", "fontSize"])] = Json(1); break;
                    case 2: n[Pick(NoteFlags)] = Json(2); break;
                    case 3: n[Pick(NoteStrings)] = Json(_random.Next(3, 5)); break;
                    case 4: n["font"] = Pick(["Mono", "Sans", "hand"]); break;
                    case 5: n["state"] = Pick(["Visible", "Hidden", "Archived", "archived"]); break;
                    case 6: n["spellCheck"] = Pick([true, false, (object?)null]); break;
                    case 7: n["handwriting"] = Pick([true, false, (object?)null]); break;
                    case 8 when _random.Next(6) == 0: n[Pick(NoteNumbers.Concat(NoteFlags).Concat(["font", "state", "createdUtc", "opacity", "unknown"]).ToList())] = Json(_random.Next(8)); break;
                }
            }
            return n;
        }
        var data = new Dictionary<string, object?>
        {
            ["version"] = _random.Next(1, 4),
            ["notes"] = ids.Take(_random.Next(1, 6)).Select(Note).ToList(),
            ["focusSet"] = ids.Where(_ => _random.Next(3) == 0).ToList(),
            ["groups"] = Enumerable.Range(0, _random.Next(3)).Select(_ => new { notes = Enumerable.Range(0, _random.Next(5)).Select(_ => Pick(ids)).ToList(), active = Pick(ids) }).ToList(),
        };
        return JsonSerializer.Serialize(data, new JsonSerializerOptions { WriteIndented = _random.Next(2) == 0 });
    }

    static readonly string[] SettingNames = typeof(Core.AppSettings).GetProperties().Where(p => p.Name != "ReadFailed").Select(p => JsonNamingPolicy.CamelCase.ConvertName(p.Name)).ToArray();

    string SettingsJson()
    {
        var sb = new StringBuilder("{");
        for (int i = _random.Next(1, 7); i > 0; i--)
        {
            var name = Pick(SettingNames);
            sb.Append(_random.Next(4) == 0 ? "\r\n  // note\r\n" : "\n ");
            object? value = name switch
            {
                _ when _random.Next(15) == 0 => Json(_random.Next(8)),
                "aiServices" => new object?[] { new { name = Text(3), baseUrl = "https://x/", apiKey = Text(3), models = new[] { Text(3), null } }, null },
                _ when name.EndsWith("Models") || name.EndsWith("Keys") => new[] { Text(3), null, "a" },
                _ when name.EndsWith("Opacity") || name.EndsWith("Size") => Json(1),
                "defaultFont" => "Hand",
                _ when name.EndsWith("Configured") || name is "keepNotesOnTop" or "noteEffects" or "fadeWhenInactive" or "allowAgents" => Json(2),
                _ => Json(3),
            };
            sb.Append($"\"{name}\": {JsonSerializer.Serialize(value)}").Append(i > 1 || _random.Next(3) == 0 ? "," : "");
        }
        return sb.Append("\n}").ToString();
    }

    string OnoteJson()
    {
        string Path() => Pick(["images/0123456789abcdef0123456789abcdef.png", "images/0123456789abcdef0123456789abcdef.jpg", "voice/0123456789abcdef0123456789abcdef.wav", "videos/0123456789abcdef0123456789abcdef.mp4", "videos/0123456789abcdef0123456789abcdef.webm", "videos/0123456789abcdef0123456789abcdef.avi", "videos/0123456789abcdef0123456789abcdef.wmv", "images/x.png"]);
        byte[] File() => [.. Pick<byte[]>([[0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4], [0xFF, 0xD8, 0xFF], [.. "RIFF"u8, 1, 2, 3, 4, .. "WAVE"u8], [.. "RIFF"u8, 1, 2, 3, 4, .. "AVI "u8], [0, 0, 0, 1, .. "ftyp"u8], [0, 0, 0, 1, .. "mdat"u8], [0x1A, 0x45, 0xDF, 0xA3], [0x30, 0x26, 0xB2, 0x75], []]), .. Enumerable.Range(0, _random.Next(6)).Select(i => (byte)i)];
        var files = Enumerable.Range(0, _random.Next(4)).Select(_ => Path()).Distinct().ToList();
        return JsonSerializer.Serialize(new Dictionary<string, object?>
        {
            ["format"] = "Open Note",
            ["version"] = _random.Next(0, 4),
            ["heading"] = Text(4),
            ["text"] = Text(5) + "\r\n" + string.Join("\r\n", files.Where(_ => _random.Next(6) > 0).Select(Core.ImageStore.Line)),
            ["color"] = Json(7),
            ["opacity"] = Json(1),
            ["fontSize"] = Json(1),
            ["mark"] = Json(7),
            ["width"] = _random.Next(-100, 10000),
            ["pictures"] = files.ToDictionary(f => f, _ => _random.Next(8) == 0 ? Text(3) : Convert.ToBase64String(File())),
        });
    }

    List<int> Wave()
    {
        var data = Enumerable.Range(0, _random.Next(400)).Select(_ => (byte)_random.Next(256)).ToArray();
        byte[] extra = _random.Next(3) == 0 ? [.. "LIST"u8, 3, 0, 0, 0, 1, 2, 3, 0] : [];
        var header = Core.WaveFile.Header(data.Length);
        if (_random.Next(4) == 0)
            header[_random.Next(header.Length)] = (byte)_random.Next(256);
        if (_random.Next(6) == 0)
            header[32] = 4; // stereo
        byte[] file = [.. header[..12], .. extra, .. header[12..], .. data, .. extra];
        return file.Take(_random.Next(5) == 0 ? _random.Next(file.Length) : file.Length).Select(b => (int)b).ToList();
    }

    (string, object[]) RandomCase(string fn)
    {
        var t = Text();
        return (fn, fn switch
        {
            "MarkupWrite" => [Enumerable.Range(0, _random.Next(1, 6)).Select(_ => Text(6)).ToList(), Enumerable.Range(0, 5).Select(_ => _random.Next(56)).ToList()],
            "ChecklistToggle" or "ChecklistEnter" or "ChecklistIsBoxAt" => [t, _random.Next(t.Length + 1)],
            "QuickInsertExpand" => [t, _random.Next(t.Length + 1), Pick(["-", ">", "a"])],
            "LanguageOf" => [t, Code(), Code()],
            "SearchMatches" => [t, Pick([Text(3), t[..Math.Min(t.Length, 3)], "cho", "GHI CHU", "cafe"])],
            "PaletteOf" => ["#" + _random.Next(0x1000000).ToString(_random.Next(2) == 0 ? "X6" : "x6")],
            "PaletteMix" => [_random.Next(0x1000000), _random.Next(0x1000000), Math.Round(_random.NextDouble() * 1.2 - 0.1, 3)],
            "SizeNext" => [_random.Next(340, 370), _random.Next(320, 340), _random.Next(3) == 0 ? _random.Next(900) : 0, _random.Next(900)],
            "OnScreen" => [new List<int> { _random.Next(-3000, 3000), _random.Next(-2000, 2000), _random.Next(1, 3000), _random.Next(1, 2000) },
                Enumerable.Range(0, _random.Next(1, 4)).SelectMany(_ => new[] { _random.Next(-3000, 3000), _random.Next(-2000, 2000), _random.Next(300, 3000), _random.Next(300, 2000) }).ToList(), 48, _random.Next(30)],
            "ThrowSpeed" => Throw(),
            "ShakeTurns" => [Path(), 90.0],
            "FlightPath" => [Doubles(2, 2000).Concat(Doubles(2, 8000)).Concat([0.0, 0.0]).Concat(Doubles(2, 4000).Select(Math.Abs)).ToList(), Enumerable.Range(0, 12).Select(_ => Pick([1 / 60.0, 1 / 60.0, 0.017, 0.2, 0.004])).ToList()],
            "Waveform" => [Wave(), _random.Next(1, 60)],
            "DateText" => [Damage(Pick(Dates))],
            "NotesFile" => [_random.Next(3) == 0 ? Damage(Pick([NotesJson(), Pick(Notes)])) : NotesJson()],
            "NoteTexts" => [NotesJson()],
            "SettingsFile" => [_random.Next(3) > 0 ? Damage(Pick([SettingsJson(), Pick(Settings)])) : SettingsJson()],
            "OnoteWrite" => [NotesJson(), Enumerable.Range(0, _random.Next(7)).Select(_ => _random.Next(256)).ToList()],
            "OnoteRead" => [_random.Next(4) == 0 ? Damage(OnoteJson()) : OnoteJson()],
            "TabsAfter" => [Enumerable.Range(0, 3 * _random.Next(1, 12)).Select(_ => _random.Next(100)).ToList()],
            "AiContextOf" => [Text(4), Text(60)],
            "AiParse" => [_random.Next(2) == 0, Damage(_random.Next(2) == 0 ? GeminiBody(Damage(Answer)) : ChatBody(Damage(Answer)))],
            "AiExtract" => [Pick(["<think>", "", "{"]) + t + Pick(["</think>", "}", ""]) + Text(4) + Pick(["}", "</think>"])],
            "AiCorrect" => [Enumerable.Range(0, _random.Next(1, 4)).Select(i => $"k{i}").ToList(), Enumerable.Range(0, _random.Next(1, 3)).Select(i => $"m{i}").ToList(), t, Enumerable.Range(0, 7).Select(_ => Pick([200, 429, 401, 403, 503, 404, 0, 1])).ToList(), ChatBody(Pick(Answers.Where(a => a != TwiceMinimal).ToList()))],
            "GeminiKeys" => [string.Concat(Enumerable.Range(0, _random.Next(8)).Select(_ => Pick(["KEY=", "\"", "'", "AIzaSyA-1111111111111111111", "AQ.22222222222222222222222", " ", ",", "\r\n", ";", "short", "é"])))],
            "GeminiMask" => [WithoutEmoji(Text(6))],
            "AgentText" => [string.Join(Pick(["\n", "\r\n"]), Enumerable.Range(0, 4).Select(_ => Pick(["- ", "* ", "- [ ] ", "* [x] ", "  - ", "\t* [X] ", ""]) + Text(3)))],
            "AgentRun" => [NotesJson(), Command(), Text(3), true],
            _ => [t],
        });
    }

    object[] Throw()
    {
        var path = Path();
        return [path, path.Count == 0 ? 10.0 : path[^1] + _random.Next(200)];
    }

    List<string> Command() => Pick<List<string>>(
    [
        ["list", "--all"], ["search", Text(2), Text(2)], ["read", "--all"], ["new", "--title", Text(4), "--text", Text(8)], ["add", Text(2), "--text", Text()], ["style", "--set", Text()], [Text(3), Text(3)],
    ]);

    static readonly string[] AtRandom =
    [
        "MarkupParse", "MarkupWrite", "MarkupRewrite", "MarkupStrip", "MarkupFromVersion1", "ChecklistToggle", "ChecklistEnter", "ChecklistIsBoxAt", "ChecklistItems", "QuickInsertExpand", "LooksVietnamese", "LanguageOf", "SearchMatches",
        "PaletteOf", "PaletteMix", "ImageLine", "SizeNext", "OnScreen", "ThrowSpeed", "ShakeTurns", "FlightPath", "Waveform", "DateText", "NotesFile", "NoteTexts", "SettingsFile", "OnoteWrite", "OnoteRead", "TabsAfter",
        "AiContextOf", "AiParse", "AiExtract", "AiCorrect", "GeminiKeys", "GeminiMask", "AgentText", "AgentRun",
    ];

    /// <summary>The same number of cases for each function.</summary>
    public IEnumerable<(string, object[])> Random(int count) => AtRandom.SelectMany(fn => Enumerable.Range(0, count).Select(_ => RandomCase(fn)));
}
