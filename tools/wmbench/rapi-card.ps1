# Dell's driver through the loader's card test (R1438), with no hand on the
# X51v: copies rp-wmcard.exe to the SD card through Windows Mobile, starts it
# over ActiveSync and prints its log. The X51v is docked, Windows Mobile up.
#
#   powershell -ExecutionPolicy Bypass -File tools/wmbench/rapi-card.ps1 -Do look
#   ... -Do start -Numbers "<file's first block> <round> <first unit> <units>"
#   ... -Do log
#
# `look` only asks: it writes nothing. It never runs a program but ours.
param([ValidateSet("look", "start", "log")][string]$Do = "look", [string]$Numbers = "")
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class RapiCard {
  [StructLayout(LayoutKind.Sequential)]
  public struct Init { public int cbSize; public IntPtr heRapiInit; public int hrRapiInit; }
  [StructLayout(LayoutKind.Sequential)]
  public struct Proc { public IntPtr hProcess, hThread; public int pid, tid; }
  [DllImport("rapi.dll")] public static extern int CeRapiInitEx(ref Init i);
  [DllImport("rapi.dll")] public static extern int CeRapiUninit();
  [DllImport("rapi.dll", CharSet = CharSet.Unicode)] public static extern IntPtr CeCreateFile(string n, uint a, uint sh, IntPtr s, uint c, uint f, IntPtr t);
  [DllImport("rapi.dll")] public static extern bool CeWriteFile(IntPtr h, byte[] b, int n, out int w, IntPtr o);
  [DllImport("rapi.dll")] public static extern bool CeReadFile(IntPtr h, byte[] b, int n, out int r, IntPtr o);
  [DllImport("rapi.dll")] public static extern bool CeCloseHandle(IntPtr h);
  [DllImport("rapi.dll")] public static extern int CeGetFileSize(IntPtr h, IntPtr high);
  [DllImport("rapi.dll")] public static extern int CeGetLastError();
  [DllImport("rapi.dll", CharSet = CharSet.Unicode)] public static extern bool CeCreateProcess(string app, string cmd, IntPtr a, IntPtr b, bool c, int d, IntPtr e, IntPtr f, IntPtr g, out Proc p);
  [DllImport("kernel32.dll")] public static extern uint WaitForSingleObject(IntPtr h, uint ms);
}
'@
$none = [IntPtr]::Zero
$bad = [IntPtr](-1)
$exe = "\SD Card\rp-wmcard.exe"
$i = New-Object RapiCard+Init
$i.cbSize = [Runtime.InteropServices.Marshal]::SizeOf($i)
if ([RapiCard]::CeRapiInitEx([ref]$i) -ne 0) { throw "ActiveSync's library refused to start" }
try {
    if ([RapiCard]::WaitForSingleObject($i.heRapiInit, 15000) -ne 0) { throw "no Windows Mobile device answered in 15 s" }
    if ($Do -ne "log") {
        $h = [RapiCard]::CeCreateFile("\SD Card\RPSDTEST.BIN", 2147483648, 3, $none, 3, 0x80, $none)
        if ($h -eq $bad) { throw "no test file on the SD card (error $([RapiCard]::CeGetLastError()))" }
        "test file: $([RapiCard]::CeGetFileSize($h, $none)) bytes"
        [void][RapiCard]::CeCloseHandle($h)
    }
    if ($Do -eq "start") {
        if ($Numbers -notmatch '^\d+ \d+ \d+ \d+$') { throw "four numbers wanted" }
        $all = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot "..\..\target\wmbench\rp-wmcard.exe"))
        $h = [RapiCard]::CeCreateFile($exe, 0x40000000, 0, $none, 2, 0x80, $none)
        if ($h -eq $bad) { throw "$exe can't be made (error $([RapiCard]::CeGetLastError()))" }
        $n = 0
        $sent = [RapiCard]::CeWriteFile($h, $all, $all.Length, [ref]$n, $none)
        [void][RapiCard]::CeCloseHandle($h)
        if (-not $sent -or $n -ne $all.Length) { throw "the program didn't go over whole" }
        $p = New-Object RapiCard+Proc
        if (-not [RapiCard]::CeCreateProcess($exe, $Numbers, $none, $none, $false, 0, $none, $none, $none, [ref]$p)) { throw "it didn't start (error $([RapiCard]::CeGetLastError()))" }
        "started: $Numbers"
    }
    if ($Do -eq "log") {
        $h = [RapiCard]::CeCreateFile("\SD Card\rp-wmcard.txt", 2147483648, 3, $none, 3, 0x80, $none)
        if ($h -eq $bad) { throw "no log yet" }
        $part = New-Object byte[] 4096
        $n = 0
        $text = ""
        while ([RapiCard]::CeReadFile($h, $part, $part.Length, [ref]$n, $none) -and $n -gt 0) { $text += [Text.Encoding]::ASCII.GetString($part, 0, $n) }
        [void][RapiCard]::CeCloseHandle($h)
        $text
    }
} finally { [void][RapiCard]::CeRapiUninit() }
