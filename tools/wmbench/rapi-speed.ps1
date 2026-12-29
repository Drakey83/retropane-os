# How fast Windows Mobile takes and gives a file over USB (R1151,
# docs/drivers/usb-pc.toml): 16 MiB of the same kind of bytes as
# `cargo xtask usbbench mtp` and `drive` move, through Windows' own
# ActiveSync library (rapi.dll) to the same SD card, timed on the PC, read
# back and compared; KB is 1,000 bytes, as usbbench counts. Run with the X51v docked, Windows Mobile up and
# connected:
#
#   powershell -ExecutionPolicy Bypass -File tools/wmbench/rapi-speed.ps1
#
# It writes one file of its own, \SD Card\rp-wmdrivers\rapi.tmp, refuses to
# start if one is there already, and deletes that one file at the end.
param([int]$Runs = 3, [string]$Log = "local\rp-wm-rapi.txt")
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Rapi {
  [StructLayout(LayoutKind.Sequential)]
  public struct Init { public int cbSize; public IntPtr heRapiInit; public int hrRapiInit; }
  [DllImport("rapi.dll")] public static extern int CeRapiInitEx(ref Init i);
  [DllImport("rapi.dll")] public static extern int CeRapiUninit();
  [DllImport("rapi.dll", CharSet = CharSet.Unicode)] public static extern bool CeCreateDirectory(string p, IntPtr s);
  [DllImport("rapi.dll", CharSet = CharSet.Unicode)] public static extern IntPtr CeCreateFile(string n, uint a, uint sh, IntPtr s, uint c, uint f, IntPtr t);
  [DllImport("rapi.dll")] public static extern bool CeWriteFile(IntPtr h, byte[] b, int n, out int w, IntPtr o);
  [DllImport("rapi.dll")] public static extern bool CeReadFile(IntPtr h, byte[] b, int n, out int r, IntPtr o);
  [DllImport("rapi.dll")] public static extern bool CeCloseHandle(IntPtr h);
  [DllImport("rapi.dll", CharSet = CharSet.Unicode)] public static extern bool CeDeleteFile(string p);
  [DllImport("rapi.dll")] public static extern int CeGetLastError();
  [DllImport("kernel32.dll")] public static extern uint WaitForSingleObject(IntPtr h, uint ms);
}
'@
$bad = [IntPtr](-1)
$dir = "\SD Card\rp-wmdrivers"
$path = "$dir\rapi.tmp"
$size = 16MB
$chunk = 64KB
$i = New-Object Rapi+Init
$i.cbSize = [Runtime.InteropServices.Marshal]::SizeOf($i)
if ([Rapi]::CeRapiInitEx([ref]$i) -ne 0) { throw "ActiveSync's library refused to start" }
$made = $false
try {
    # (never waits for ever: with no device the event stays unset)
    if ([Rapi]::WaitForSingleObject($i.heRapiInit, 15000) -ne 0) { throw "no Windows Mobile device answered in 15 s" }
    # Only after rp-wmdrivers has finished: both together spoil its sound and
    # video figures and these. Its log then ends in "# done" (never asked for
    # over and over: that would disturb it too).
    $h = [Rapi]::CeCreateFile("$dir\rp-wm-drivers.txt", 2147483648, 3, [IntPtr]::Zero, 3, 0x80, [IntPtr]::Zero)
    if ($h -eq $bad) { throw "rp-wmdrivers has no log yet: run it first, and start this when its screen says Done" }
    $part = New-Object byte[] 4096
    $text = ""
    $n = 0
    while ([Rapi]::CeReadFile($h, $part, $part.Length, [ref]$n, [IntPtr]::Zero) -and $n -gt 0) { $text += [Text.Encoding]::ASCII.GetString($part, 0, $n) }
    [void][Rapi]::CeCloseHandle($h)
    if (-not $text.TrimEnd().EndsWith("# done")) { throw "rp-wmdrivers is still running: start this when its screen says Done" }
    [void][Rapi]::CeCreateDirectory($dir, [IntPtr]::Zero)
    $data = New-Object byte[] $size
    (New-Object Random 1151).NextBytes($data)
    $sha = [Security.Cryptography.SHA256]::Create()
    $want = [BitConverter]::ToString($sha.ComputeHash($data))
    $piece = New-Object byte[] $chunk
    $n = 0
    $lines = @("RetroPane rapi-speed: $size bytes, $chunk at a time, $Runs runs, $(Get-Date -Format s)")
    foreach ($run in 1..$Runs) {
        # new file only the first time: one that is there is not ours
        $h = [Rapi]::CeCreateFile($path, 0x40000000, 0, [IntPtr]::Zero, $(if ($made) { 2 } else { 1 }), 0x80, [IntPtr]::Zero)
        if ($h -eq $bad) { throw "$path can't be made (error $([Rapi]::CeGetLastError()))" }
        $made = $true
        $t = [Diagnostics.Stopwatch]::StartNew()
        for ($at = 0; $at -lt $size; $at += $chunk) {
            [Buffer]::BlockCopy($data, $at, $piece, 0, $chunk)
            if (-not [Rapi]::CeWriteFile($h, $piece, $chunk, [ref]$n, [IntPtr]::Zero) -or $n -ne $chunk) { [void][Rapi]::CeCloseHandle($h); throw "write stopped at $at" }
        }
        [void][Rapi]::CeCloseHandle($h)
        $up = $t.ElapsedMilliseconds
        $h = [Rapi]::CeCreateFile($path, 2147483648, 1, [IntPtr]::Zero, 3, 0x80, [IntPtr]::Zero)
        if ($h -eq $bad) { throw "$path can't be opened again" }
        $back = New-Object byte[] $size
        $t = [Diagnostics.Stopwatch]::StartNew()
        for ($at = 0; $at -lt $size; $at += $n) {
            if (-not [Rapi]::CeReadFile($h, $piece, $chunk, [ref]$n, [IntPtr]::Zero) -or $n -eq 0) { [void][Rapi]::CeCloseHandle($h); throw "read stopped at $at" }
            [Buffer]::BlockCopy($piece, 0, $back, $at, $n)
        }
        $down = $t.ElapsedMilliseconds
        [void][Rapi]::CeCloseHandle($h)
        $same = [BitConverter]::ToString($sha.ComputeHash($back)) -eq $want
        $lines += "run ${run}: from the PC $([int]($size / $up)) KB/s ($up ms), to the PC $([int]($size / $down)) KB/s ($down ms), read back identical: $same"
    }
    $lines | Tee-Object -FilePath $Log
} finally {
    if ($made) { "test file removed: $([Rapi]::CeDeleteFile($path))" }
    [void][Rapi]::CeRapiUninit()
}
