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
param([int]$Runs = 3, [string]$Log = "local\rp-wm-usblink.txt", [string]$Axim = "169.254.2.1", [int]$Size = 16MB, [int]$WaitS = 90, [string]$Com = "", [switch]$Probe)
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
            $d = Get-CimInstance Win32_PnPEntity -Filter "PNPDeviceID LIKE 'USB\\VID[_]1209&PID[_]0003%'" |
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
    # (which order a stop was in, and when: 2026-12-31 it took guessing)
    $script:lines += "$(Get-Date -Format HH:mm:ss.fff) $what $n"
    [BitConverter]::GetBytes($n).CopyTo($h, 1)
    $s.Write($h, 0, 5)
}
# Windows' serial driver refuses one 16 MiB write ("The parameter is
# incorrect", X51v 2026-12-26): given in pieces, reads asked for the same way.
$piece = 256KB
function Give([byte[]]$b, [int]$n) {
    for ($at = 0; $at -lt $n; $at += $piece) { $s.Write($b, $at, [Math]::Min($piece, $n - $at)) }
}
function Done {
    $b = $s.ReadByte()
    if ($b -eq [int][char]'k') { return }
    # RetroPane's says why, a line; Windows Mobile's program only stops
    $why = ""
    if ($Com -and $b -eq [int][char]'e') {
        $c.ReadTimeout = 3000
        try { while (($x = $s.ReadByte()) -gt 10) { $why += [char]$x } } catch { }
    }
    # A wrong byte is data, or a line of the Axim's: what else came with it
    if ($Com) {
        Start-Sleep -Milliseconds 500
        $more = New-Object byte[] 65536
        $c.ReadTimeout = 500
        $k = $(try { $s.Read($more, 0, $more.Length) } catch { 0 })
        $why += " then $k bytes: " + (($more[0..63] | ForEach-Object { $_.ToString("x2") }) -join "")
    }
    throw "the Axim stopped in the middle: answer $b $why"
}
function Take([byte[]]$to, [int]$n) {
    for ($at = 0; $at -lt $n; $at += $k) { $k = $s.Read($to, $at, [Math]::Min($piece, $n - $at)); if ($k -le 0) { throw "the Axim stopped at $at" } }
}
$lines = @("RetroPane usb-link: $Size bytes, $Runs runs, over $(if ($Com) { $Com } else { $Axim }), $(Get-Date -Format s)")
# Where RetroPane's sending goes wrong, if it does (-Probe, 2026-12-31): no
# figure. Its buffer is a known pattern until the first bytes come in, so what
# it sends is held against it byte for byte: a packet sent twice or left out
# says where. Small first; then the other way.
# 'S' waits by asking the port without a pause, 'C' looks once a millisecond:
# the same bytes both ways, so one run says whether the asking does it. After
# a wrong one what is left over is read away, and the next still goes.
function Sent([char]$how, [int]$n) {
    Order $how $n
    $got = New-Object byte[] $n
    $t = [Diagnostics.Stopwatch]::StartNew()
    Take $got $n
    $ms = [Math]::Max(1, $t.ElapsedMilliseconds)
    $at = $(for ($i = 0; $i -lt $n; $i++) { if ($got[$i] -ne $pat[$i % $pat.Length]) { $i; break } })
    if ($null -ne $at) {
        $end = [Math]::Min($at + 191, $n - 1)
        $script:lines += "$how ${n}: DIFFERS from byte $at ($([Math]::Floor($at / 64)) packets, $($at % 32768) into its piece): " + (($got[$at..$end] | ForEach-Object { $_.ToString("x2") }) -join "")
        $c.ReadTimeout = 700
        $more = New-Object byte[] 65536
        $over = 0
        try { while (($k = $s.Read($more, 0, $more.Length)) -gt 0) { $over += $k } } catch { }
        $c.ReadTimeout = 120000
        $script:lines += "$how ${n}: $over bytes more than asked, the answer among them"
        return
    }
    $script:lines += "$how ${n}: every byte right, $([int]($n / $ms)) KB/s"
    Done
}
if ($Probe) {
    $pat = New-Object byte[] 32768
    for ([long]$i = 0; $i -lt $pat.Length; $i++) { $pat[$i] = [byte]((($i * 0x9E3779B1L) -band 0xFFFFFFFFL) -shr 24) }
    try {
        # (six ways at the same bytes, each wrong one drained and the next
        # still sent, R1512; then the right ones' speed in 16 MB)
        $right = @()
        foreach ($way in 'S', 'C', '6', '8', 'P', 'K') {
            $was = $lines.Count
            foreach ($n in 32KB, 1MB) { Sent $way $n }
            if (-not ($lines[$was..($lines.Count - 1)] -match 'DIFFERS')) { $right += $way }
        }
        $lines += "right: $($right -join ' ')"
        foreach ($way in $right) { Sent $way 16MB }
        foreach ($n in 32KB, 64KB, 1MB, 4MB, 16MB) { Order 'N' $n; Give $data $n; Done; $lines += "N ${n}: taken" }
        Order 'Q' 0
        $lines += "$(Get-Date -Format HH:mm:ss.fff) # done"
    } catch {
        $lines += "$(Get-Date -Format HH:mm:ss.fff) # stopped: $_"
        throw
    } finally {
        $lines
        $lines | Set-Content -Encoding ascii $Log
        # (last: it throws where the Axim has gone, and took a run's findings with it, 2026-12-31)
        try { $c.Close() } catch { }
    }
    return
}
try {
    $back = New-Object byte[] $Size
    # (RetroPane's cable alone first: a stop at the card leaves its figures)
    foreach ($kind in $(if ($Com) { "cable alone", "card" } else { "card", "cable alone" })) {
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
    $lines
    $lines | Set-Content -Encoding ascii $Log
    # (last: it throws where the Axim has gone, and took a run's findings with it, 2026-12-31)
    try { $c.Close() } catch { }
}
