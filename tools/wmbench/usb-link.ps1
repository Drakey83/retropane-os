# Dell's USB speed without ActiveSync (R1151, docs/drivers/usb-pc.toml): the
# PC calls rp-wmredo.exe (tools/wmbench/rp-wmdrivers.c) over the network
# Windows Mobile makes on its USB cable, moves 16 MiB of random bytes to a
# file on the SD card and back, timed on the PC and compared, then the same
# with no card in it (the cable and Dell's driver alone). KB is 1,000 bytes,
# as usbbench counts. Outgoing calls only: no firewall rule, no setting
# changed. The Axim deletes its one test file at the end.
#
#   powershell -ExecutionPolicy Bypass -File tools/wmbench/usb-link.ps1
#
# Start it when the program's screen says Done. RetroPane's side is timed by
# the same orders with -Com auto (the port of its own USB number, waited for)
# or -Com COMn, while that program runs.
param([int]$Runs = 3, [string]$Log = "local\rp-wm-usblink.txt", [string]$Axim = "169.254.2.1", [int]$Size = 16MB, [int]$WaitS = 90, [string]$Com = "")
$ErrorActionPreference = "Stop"
$data = New-Object byte[] $Size
(New-Object Random 1151).NextBytes($data)
$sha = [Security.Cryptography.SHA256]::Create()
$want = [BitConverter]::ToString($sha.ComputeHash($data))
$c = $null
if ($Com) {
    # RetroPane's side: rp-usb built with RP_USB_LINK=1, the same orders over
    # its own link (boot/usb/src/link.rs).
    # Its first plug-in can take Windows a while, and an entry listed isn't a
    # port that opens (2026-12-26): each try finds it again.
    $end = [DateTime]::Now.AddSeconds($WaitS)
    while ($true) {
        $name = $Com
        if ($Com -eq "auto") {
            $d = Get-CimInstance Win32_PnPEntity -Filter "PNPDeviceID LIKE 'USB\\VID[_]1209&PID[_]0002%'" |
                Where-Object { $_.Name -match '\(COM\d+\)' } | Select-Object -First 1
            $name = $(if ($d) { [regex]::Match($d.Name, 'COM\d+').Value })
        }
        $why = "no port of the test's own"
        if ($name) {
            $p = New-Object IO.Ports.SerialPort $name, 115200
            try { $p.Open(); $p.Close(); Start-Sleep -Milliseconds 300; break } catch { $why = "${name}: $($_.Exception.InnerException.Message)" }
        }
        if ([DateTime]::Now -gt $end) { throw "the Axim's port never opened in $WaitS s ($why)" }
        Start-Sleep -Milliseconds 500
    }
    "port $name"
    $c = New-Object IO.Ports.SerialPort $name, 115200
    $c.ReadBufferSize = 1MB
    $c.DtrEnable = $true
    $c.ReadTimeout = 120000
    $c.WriteTimeout = 120000
    $c.Open()
    $c.DiscardInBuffer()
    $s = $c.BaseStream
}
$end = [DateTime]::Now.AddSeconds($WaitS)
while (-not $c) {
    $try = New-Object Net.Sockets.TcpClient
    try {
        if ($try.ConnectAsync($Axim, 5711).Wait(3000)) { $c = $try }
    } catch { }
    if (-not $c) {
        $try.Close()
        if ([DateTime]::Now -gt $end) { throw "nothing answers at ${Axim}: no USB network, or the program isn't at its Done screen" }
        Start-Sleep -Milliseconds 500
    }
}
if (-not $Com) {
    $c.ReceiveTimeout = 120000
    $c.SendTimeout = 120000
    $s = $c.GetStream()
}
function Order([char]$what, [int]$n) {
    $h = New-Object byte[] 5
    $h[0] = [byte]$what
    [BitConverter]::GetBytes($n).CopyTo($h, 1)
    $s.Write($h, 0, 5)
}
# Windows' serial driver refuses one 16 MiB write ("The parameter is
# incorrect", X51v 2026-12-26): given in pieces, reads asked for the same way.
$piece = 256KB
function Give([byte[]]$b, [int]$n) {
    for ($at = 0; $at -lt $n; $at += $piece) { $s.Write($b, $at, [Math]::Min($piece, $n - $at)) }
}
function Done { if ($s.ReadByte() -ne [int][char]'k') { throw "the Axim stopped in the middle" } }
function Take([byte[]]$to, [int]$n) {
    for ($at = 0; $at -lt $n; $at += $k) { $k = $s.Read($to, $at, [Math]::Min($piece, $n - $at)); if ($k -le 0) { throw "the Axim stopped at $at" } }
}
$lines = @("RetroPane usb-link: $Size bytes, $Runs runs, over $(if ($Com) { $Com } else { $Axim }), $(Get-Date -Format s)")
try {
    $back = New-Object byte[] $Size
    foreach ($kind in "card", "cable alone") {
        $up, $down = $(if ($kind -eq "card") { 'W', 'R' } else { 'N', 'S' })
        foreach ($run in 1..$Runs) {
            $t = [Diagnostics.Stopwatch]::StartNew()
            Order $up $Size; Give $data $Size; Done
            $a = [Math]::Max(1, $t.ElapsedMilliseconds)
            $t = [Diagnostics.Stopwatch]::StartNew()
            Order $down $Size; Take $back $Size; Done
            $b = [Math]::Max(1, $t.ElapsedMilliseconds)
            $same = $(if ($kind -eq "card") { "read back identical: " + ([BitConverter]::ToString($sha.ComputeHash($back)) -eq $want) } else { "no card" })
            $lines += "$kind run ${run}: from the PC $([int]($Size / $a)) KB/s ($a ms), to the PC $([int]($Size / $b)) KB/s ($b ms), $same"
        }
    }
    Order 'Q' 0
    $lines += "# done"
} catch {
    $lines += "# stopped: $_"
    throw
} finally {
    $c.Close()
    $lines
    $lines | Set-Content -Encoding ascii $Log
}
