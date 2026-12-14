using System.Text;
using OpenNote.Oracle;

Console.OutputEncoding = new UTF8Encoding(false);
switch (args)
{
    case ["tables", var coreSrc]:
        Tables.Write(coreSrc);
        return 0;
    default:
        Console.Error.WriteLine("oracle tables <core/src>");
        return 2;
}
