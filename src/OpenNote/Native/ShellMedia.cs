using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media.Imaging;

namespace OpenNote.Native;

/// <summary>What Explorer knows about a video without playing it: a still picture, its length and size.</summary>
internal static class ShellMedia
{
    [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellItemImageFactory
    {
        [PreserveSig] int GetImage(SIZE size, int flags, out nint bitmap);
    }

    [ComImport, Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore
    {
        void GetCount(out uint count);
        void GetAt(uint index, out PROPERTYKEY key);
        [PreserveSig] int GetValue(in PROPERTYKEY key, out PROPVARIANT value);
    }

    [StructLayout(LayoutKind.Sequential)] struct SIZE { public int Width, Height; }
    [StructLayout(LayoutKind.Sequential, Pack = 4)] struct PROPERTYKEY { public Guid Format; public uint Id; }
    [StructLayout(LayoutKind.Explicit, Size = 24)] struct PROPVARIANT { [FieldOffset(0)] public ushort Type; [FieldOffset(8)] public ulong Value; }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    static extern void SHCreateItemFromParsingName(string path, nint context, in Guid id, [MarshalAs(UnmanagedType.Interface)] out IShellItemImageFactory item);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SHGetPropertyStoreFromParsingName(string path, nint context, int flags, in Guid id, [MarshalAs(UnmanagedType.Interface)] out IPropertyStore? store);

    [DllImport("gdi32.dll")] static extern bool DeleteObject(nint handle);

    /// <summary>A frame of the video, at most <paramref name="size"/> pixels wide or high; null when Windows can't make one.</summary>
    public static BitmapSource? Thumbnail(string file, int size)
    {
        const int biggerSizeOk = 1, thumbnailOnly = 8;
        SHCreateItemFromParsingName(file, 0, typeof(IShellItemImageFactory).GUID, out var item);
        if (item.GetImage(new SIZE { Width = size, Height = size }, biggerSizeOk | thumbnailOnly, out var bitmap) != 0)
            return null;
        try
        {
            var picture = Imaging.CreateBitmapSourceFromHBitmap(bitmap, 0, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
            picture.Freeze();
            return picture;
        }
        finally
        {
            DeleteObject(bitmap);
        }
    }

    /// <summary>The length Windows reads from the file, or zero.</summary>
    public static TimeSpan Length(string file)
    {
        var duration = new PROPERTYKEY { Format = new Guid("64440490-4C8B-11D1-8B70-080036B11A03"), Id = 3 }; // System.Media.Duration, in 100 ns
        const ushort ui8 = 21;
        return SHGetPropertyStoreFromParsingName(file, 0, 0, typeof(IPropertyStore).GUID, out var store) == 0 && store is not null
            && store.GetValue(duration, out var value) == 0 && value.Type == ui8 ? TimeSpan.FromTicks((long)value.Value) : default;
    }
}
