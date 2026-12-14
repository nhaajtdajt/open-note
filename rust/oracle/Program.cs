using System.IO;
using System.Reflection;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using OpenNote.Oracle;

// oracle tables <core/src>              writes the Rust tables taken from the C# code
// oracle record <file> [seed] [count]   asks the C# app's Core and writes {"fn","args","ok"} lines, which core/tests/replay.rs compares with the port
// oracle inputs [seed] [count]          only the random questions, for rust-anything's `record --inputs` and `fuzz --generator`
var json = new JsonSerializerOptions { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
int Number(int at, int otherwise) => args.Length > at ? int.Parse(args[at]) : otherwise;
switch (args.FirstOrDefault())
{
    case "tables":
        Tables.Write(args[1]);
        return 0;
    case "record":
        using (var file = new StreamWriter(args[1], false, new UTF8Encoding(false)) { NewLine = "\n" })
        {
            // Times are shown in local time: a PC in another zone skips the cases that have them.
            var here = TimeZoneInfo.Local.GetUtcOffset(new DateTime(2026, 11, 7)).TotalMinutes;
            file.WriteLine(JsonSerializer.Serialize(new { zone = here }));
            foreach (var (fn, inputs) in new Cases(Number(2, 1)).All(Number(3, 60)).DistinctBy(c => c.Fn + JsonSerializer.Serialize(c.Args)))
            {
                var method = typeof(Facade).GetMethod(fn) ?? throw new MissingMethodException(fn);
                file.WriteLine(JsonSerializer.Serialize(new { fn, args = inputs, ok = method.Invoke(null, inputs) }, json));
            }
        }
        return 0;
    case "inputs":
        using (var output = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)) { NewLine = "\n" })
        {
            foreach (var (fn, inputs) in new Cases(Number(1, int.Parse(Environment.GetEnvironmentVariable("RUST_ANYTHING_SEED") ?? "1"))).Random(Number(2, 20)))
                output.WriteLine(JsonSerializer.Serialize(new { fn, args = inputs }, json));
        }
        return 0;
    default:
        Console.Error.WriteLine("oracle tables <core/src> | record <file> [seed] [count] | inputs [seed] [count]");
        return 2;
}
