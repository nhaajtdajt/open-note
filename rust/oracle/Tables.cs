using System.IO;
using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using OpenNote.Core;

namespace OpenNote.Oracle;

/// <summary>Writes the Rust tables taken from the running C# code, so nothing is typed over by hand.</summary>
static class Tables
{
    public static void Write(string coreSrc)
    {
        File.WriteAllText(Path.Combine(coreSrc, "translations.rs"), Translations());
        File.WriteAllText(Path.Combine(coreSrc, "json_ranges.rs"), JsonRanges());
    }

    static string Literal(string s) =>
        "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"").Replace("\n", "\\n").Replace("\r", "\\r").Replace("\t", "\\t") + "\"";

    static string Translations()
    {
        string[] codes = ["vi", "zh", "es", "ja", "ko", "fr"];
        var sb = new StringBuilder("""
            //! Every phrase of the app in the seven display languages, one row per phrase. Written by
            //! `oracle tables` from `Core/Translations.cs`: change it there and run that again.

            /// English (the key), then the other languages in the order of `Language::all`. {0}-style blanks are
            /// the same in every column.
            #[rustfmt::skip]
            static ROWS: &[[&str; 7]] = &[

            """.Replace("\r", ""));
        foreach (var en in Core.Translations.English)
            sb.Append("    [").AppendJoin(", ", codes.Select(c => Core.Translations.Table[c][en]).Prepend(en).Select(Literal)).Append("],\n");
        sb.Append("""
            ];

            /// Every English phrase that has a row.
            pub fn english() -> impl Iterator<Item = &'static str> {
                ROWS.iter().map(|row| row[0])
            }

            /// A phrase in the language at this place in `Language::all` (`Translations.Table`).
            pub fn find(english: &str, language: usize) -> Option<&'static str> {
                ROWS.iter().find(|row| row[0] == english).map(|row| row[language])
            }

            """.Replace("\r", ""));
        return sb.ToString();
    }

    static string JsonRanges()
    {
        var ranges = new List<(int First, int Last)>();
        for (int c = 0; c <= 0xFFFF; c++)
        {
            var s = ((char)c).ToString();
            if (char.IsSurrogate((char)c) || JavaScriptEncoder.UnsafeRelaxedJsonEscaping.Encode(s) != s)
                continue;
            if (ranges.Count > 0 && ranges[^1].Last == c - 1)
                ranges[^1] = (ranges[^1].First, c);
            else
                ranges.Add((c, c));
        }
        var sb = new StringBuilder("""
            //! The characters `JavaScriptEncoder.UnsafeRelaxedJsonEscaping` doesn't escape (first, last), up to
            //! U+FFFF; everything after is escaped. Written by `oracle tables` from .NET itself.

            #[rustfmt::skip]
            pub(crate) static AS_IS: &[(u16, u16)] = &[
            """.Replace("\r", ""));
        for (int i = 0; i < ranges.Count; i++)
            sb.Append(i % 8 == 0 ? "\n    " : " ").Append($"(0x{ranges[i].First:X}, 0x{ranges[i].Last:X}),");
        return sb.Append("\n];\n").ToString();
    }
}
