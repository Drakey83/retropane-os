# Decodes an audio file (MP3, WMA, anything Windows' Media Foundation reads)
# to raw 32-bit float PCM, interleaved, with Windows' own decoder: the
# reference our MP3 decoder is held to (R708, docs/research/music-player.md
# step 3). Nothing is downloaded: Media Foundation is part of Windows, and
# the C# below is compiled by PowerShell itself.
#
#   powershell -File tools/music/mfdecode.ps1 <in> <out.f32>
#
# Prints one line: "rate <hz> channels <n> frames <n>". The owner's songs
# are decoded only into local/ (they never leave the PC).
param(
    [Parameter(Mandatory = $true)][string]$In,
    [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;

[ComImport, Guid("2cd2d921-c447-44a7-a13c-4adabfc247e3"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMFAttributes {
    void GetItem(); void GetItemType(); void CompareItem(); void Compare();
    [PreserveSig] int GetUINT32([In] ref Guid key, out uint v);
    void GetUINT64(); void GetDouble(); void GetGUID(); void GetStringLength();
    void GetString(); void GetAllocatedString(); void GetBlobSize(); void GetBlob();
    void GetAllocatedBlob(); void GetUnknown(); void SetItem(); void DeleteItem();
    void DeleteAllItems();
    [PreserveSig] int SetUINT32([In] ref Guid key, uint v);
    void SetUINT64(); void SetDouble();
    [PreserveSig] int SetGUID([In] ref Guid key, [In] ref Guid v);
    void SetString(); void SetBlob(); void SetUnknown(); void LockStore();
    void UnlockStore(); void GetCount(); void GetItemByIndex(); void CopyAllItems();
}

[ComImport, Guid("44ae0fa8-ea31-4109-8d2e-4cae4997c555"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMFMediaType {
    void GetItem(); void GetItemType(); void CompareItem(); void Compare();
    [PreserveSig] int GetUINT32([In] ref Guid key, out uint v);
    void GetUINT64(); void GetDouble(); void GetGUID(); void GetStringLength();
    void GetString(); void GetAllocatedString(); void GetBlobSize(); void GetBlob();
    void GetAllocatedBlob(); void GetUnknown(); void SetItem(); void DeleteItem();
    void DeleteAllItems();
    [PreserveSig] int SetUINT32([In] ref Guid key, uint v);
    void SetUINT64(); void SetDouble();
    [PreserveSig] int SetGUID([In] ref Guid key, [In] ref Guid v);
    void SetString(); void SetBlob(); void SetUnknown(); void LockStore();
    void UnlockStore(); void GetCount(); void GetItemByIndex(); void CopyAllItems();
    void GetMajorType(); void IsCompressedFormat(); void IsEqual();
    void GetRepresentation(); void FreeRepresentation();
}

[ComImport, Guid("045fa593-8799-42b8-bc8d-8968c6453507"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMFMediaBuffer {
    [PreserveSig] int Lock(out IntPtr p, out uint max, out uint cur);
    [PreserveSig] int Unlock();
    [PreserveSig] int GetCurrentLength(out uint n);
    void SetCurrentLength(); void GetMaxLength();
}

[ComImport, Guid("c40a00f2-b93a-4d80-ae8c-5a1c634f58e4"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMFSample {
    void GetItem(); void GetItemType(); void CompareItem(); void Compare();
    void GetUINT32(); void GetUINT64(); void GetDouble(); void GetGUID();
    void GetStringLength(); void GetString(); void GetAllocatedString();
    void GetBlobSize(); void GetBlob(); void GetAllocatedBlob(); void GetUnknown();
    void SetItem(); void DeleteItem(); void DeleteAllItems(); void SetUINT32();
    void SetUINT64(); void SetDouble(); void SetGUID(); void SetString();
    void SetBlob(); void SetUnknown(); void LockStore(); void UnlockStore();
    void GetCount(); void GetItemByIndex(); void CopyAllItems();
    void GetSampleFlags(); void SetSampleFlags(); void GetSampleTime();
    void SetSampleTime(); void GetSampleDuration(); void SetSampleDuration();
    void GetBufferCount(); void GetBufferByIndex();
    [PreserveSig] int ConvertToContiguousBuffer(out IMFMediaBuffer b);
}

[ComImport, Guid("70ae66f2-c809-4e4f-8915-bdcb406b7993"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMFSourceReader {
    void GetStreamSelection();
    [PreserveSig] int SetStreamSelection(uint stream, [MarshalAs(UnmanagedType.Bool)] bool sel);
    void GetNativeMediaType();
    [PreserveSig] int GetCurrentMediaType(uint stream, out IMFMediaType t);
    [PreserveSig] int SetCurrentMediaType(uint stream, IntPtr reserved, IMFMediaType t);
    void SetCurrentPosition();
    [PreserveSig] int ReadSample(uint stream, uint flags, out uint actual, out uint streamFlags, out long ts, out IMFSample s);
}

public static class MfDecode {
    [DllImport("mfplat.dll")] static extern int MFStartup(uint ver, uint flags);
    [DllImport("mfplat.dll")] static extern int MFShutdown();
    [DllImport("mfplat.dll")] static extern int MFCreateMediaType(out IMFMediaType t);
    [DllImport("mfreadwrite.dll", CharSet = CharSet.Unicode)]
    static extern int MFCreateSourceReaderFromURL(string url, IntPtr attrs, out IMFSourceReader r);

    const uint AUDIO = 0xFFFFFFFD; // MF_SOURCE_READER_FIRST_AUDIO_STREAM
    const uint ALL = 0xFFFFFFFE;   // MF_SOURCE_READER_ALL_STREAMS
    const uint END = 2;            // MF_SOURCE_READERF_ENDOFSTREAM
    static Guid MAJOR = new Guid("48eba18e-f8c9-4687-bf11-0a74c9f96a8f");
    static Guid SUB = new Guid("f7e34c9a-42e8-4714-b74b-cb29d72c35e5");
    static Guid AUDIO_TYPE = new Guid("73647561-0000-0010-8000-00aa00389b71");
    static Guid FLOAT = new Guid("00000003-0000-0010-8000-00aa00389b71");
    static Guid BITS = new Guid("f2deb57f-40fa-4764-aa33-ed4f2d1ff669");
    static Guid CHANNELS = new Guid("37e48bf5-645e-4c5b-89de-ada9e29b696a");
    static Guid RATE = new Guid("5faeeae7-0290-4c31-9e8a-c534f68d9dba");

    static void Ok(int hr, string what) {
        if (hr < 0) throw new Exception(what + ": 0x" + hr.ToString("X8"));
    }

    public static string Run(string inPath, string outPath) {
        Ok(MFStartup(0x00020070, 0), "MFStartup");
        try {
            IMFSourceReader r;
            Ok(MFCreateSourceReaderFromURL(Path.GetFullPath(inPath), IntPtr.Zero, out r), "open");
            Ok(r.SetStreamSelection(ALL, false), "deselect");
            Ok(r.SetStreamSelection(AUDIO, true), "select audio");
            IMFMediaType want;
            Ok(MFCreateMediaType(out want), "media type");
            Ok(want.SetGUID(ref MAJOR, ref AUDIO_TYPE), "major");
            Ok(want.SetGUID(ref SUB, ref FLOAT), "float");
            Ok(want.SetUINT32(ref BITS, 32), "bits");
            Ok(r.SetCurrentMediaType(AUDIO, IntPtr.Zero, want), "set type");
            IMFMediaType got;
            Ok(r.GetCurrentMediaType(AUDIO, out got), "get type");
            uint rate, ch;
            Ok(got.GetUINT32(ref RATE, out rate), "rate");
            Ok(got.GetUINT32(ref CHANNELS, out ch), "channels");
            long bytes = 0;
            using (var o = File.Create(outPath)) {
                for (;;) {
                    uint actual, flags; long ts; IMFSample s;
                    Ok(r.ReadSample(AUDIO, 0, out actual, out flags, out ts, out s), "read");
                    if (s != null) {
                        IMFMediaBuffer b;
                        Ok(s.ConvertToContiguousBuffer(out b), "buffer");
                        IntPtr p; uint max, cur;
                        Ok(b.Lock(out p, out max, out cur), "lock");
                        var a = new byte[cur];
                        Marshal.Copy(p, a, 0, (int)cur);
                        b.Unlock();
                        o.Write(a, 0, a.Length);
                        bytes += cur;
                        Marshal.ReleaseComObject(b);
                        Marshal.ReleaseComObject(s);
                    }
                    if ((flags & END) != 0) break;
                }
            }
            return "rate " + rate + " channels " + ch + " frames " + (bytes / 4 / ch);
        } finally {
            MFShutdown();
        }
    }
}
'@

[MfDecode]::Run($In, $Out)
