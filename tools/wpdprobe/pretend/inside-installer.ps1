# The test Windows' second set (R66): LegacySync's own installer, Windows'
# choice of driver, the look, drive mode, and the removal. Then it turns off.
$ErrorActionPreference='Continue'; $out='C:\rp\out'; New-Item -ItemType Directory -Force $out | Out-Null
Start-Transcript "$out\log.txt"
function Step($name,[scriptblock]$b){ "== $name"; try{ . $b }catch{ "FAILED $name : $($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))" } }
$n=0; while(-not (Get-Process explorer -ErrorAction Ignore) -and $n -lt 90){ Start-Sleep 2; $n++ }; Start-Sleep 15
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
function Shot($name){ $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; $g=[Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0,0,0,0,$i.Size); $i.Save("$out\$name.png"); $g.Dispose(); $i.Dispose() }
function Tell($id){ $k="HKLM:\SYSTEM\CurrentControlSet\Enum\$id"; $e=Get-ItemProperty $k; $d=(Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Control\Class\$($e.Driver)" -ErrorAction Ignore)
  "  $id : inf=$($d.InfPath) section=$($d.InfSection) match=$($d.MatchingDeviceId) provider=$($d.ProviderName) service=$($e.Service)"
  "  stack: $((Get-ItemProperty "$k\Device Parameters\WUDF" -ErrorAction Ignore).DriverList -join ' then ')  icon: $((Get-ItemProperty "$k\Device Parameters" -ErrorAction Ignore).Icons)" }
$ls='C:\rp\legacysync.exe'
Step 'clear the first test' {
  C:\rp\devcon.exe remove '@ROOT\WPD\*' | Out-String; C:\rp\devcon.exe remove '@ROOT\RP*' | Out-String
  foreach($s in 'Root','TrustedPublisher'){ Get-ChildItem "Cert:\LocalMachine\$s" | Where-Object Subject -match 'LegacySync|RetroPane test' | Remove-Item }
  foreach($i in Get-ChildItem C:\Windows\INF\oem*.inf | Where-Object { Select-String -Path $_ -SimpleMatch 'RetroPane test' -Quiet }){ pnputil /delete-driver $i.Name /uninstall /force | Out-String }
}
Add-Type -TypeDefinition (Get-Content -Raw C:\rp\ShellIcon.cs)
New-Item -ItemType Directory -Force C:\rp\filter | Out-Null; Remove-Item C:\rp\filter\* -ErrorAction Ignore
icacls C:\rp\filter /grant '*S-1-1-0:(OI)(CI)F' '*S-1-5-12:(OI)(CI)F' '*S-1-5-33:(OI)(CI)F' | Out-Null
Step 'the pretend Axim, no icons of its own, our filter above it' {
  $c=New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=RetroPane test, this PC only' -CertStoreLocation Cert:\LocalMachine\My
  foreach($s in 'Root','TrustedPublisher'){ $st=New-Object Security.Cryptography.X509Certificates.X509Store $s,'LocalMachine'; $st.Open('ReadWrite'); $st.Add((New-Object Security.Cryptography.X509Certificates.X509Certificate2 (,$c.RawData))); $st.Close() }
  "signed: $((Set-AuthenticodeSignature -FilePath C:\rp\two\rpaxim.cat -Certificate $c -HashAlgorithm SHA256).Status)"
  $p=Start-Process C:\rp\devcon.exe -ArgumentList 'install','C:\rp\two\rpaxim.inf','Root\RP_PRETEND_AXIM' -PassThru -RedirectStandardOutput "$out\devcon.txt"
  if(-not $p.WaitForExit(60000)){ 'stuck'; Shot 'stuck'; $p.Kill() }; Get-Content "$out\devcon.txt"; Start-Sleep 8
  Get-PnpDevice -Class WPD | ForEach-Object { "$($_.Status) $($_.FriendlyName) $($_.InstanceId)"; Tell $_.InstanceId; "  belongs to: $((Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName DEVPKEY_Device_ContainerId).Data)" }
}
C:\rp\devcon.exe install C:\rp\two\rpaxim.inf Root\RP_PRETEND_AXIM | Out-String; Start-Sleep 6
'done' | Out-File "$out\device.txt"
$sh=New-Object -ComObject Shell.Application
function Dev($n){ $sh.Namespace(17).Items() | Where-Object { $_.Path -match "root#wpd#$n" } | Select-Object -First 1 }
# Explorer's own word on the view: 1 icons, 4 details, 6 tiles.
function Look($n,$shot,$pick){
  $d=Dev $n; $d.InvokeVerb(); Start-Sleep 9; $w=@($sh.Windows())[-1]
  "$shot : view $($w.Document.CurrentViewMode) size $($w.Document.IconSize)"; Shot $shot
  if($pick){ $w.Document.CurrentViewMode=$pick; Start-Sleep 2; "picked $($w.Document.CurrentViewMode)" }
  foreach($x in @($sh.Windows())){ $x.Quit() }; Start-Sleep 2
}
function Bags { $b='HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags'; Get-ChildItem $b -Recurse | Where-Object { $_.GetValueNames() -match 'Sniffed|LegacySync|^Mode$' } | ForEach-Object { $q=$_; "  $($q.Name -replace '.*Bags','') $(('SniffedFolderType','Mode','LogicalViewMode','IconSize','LegacySyncTiles' | Where-Object { $null -ne $q.GetValue($_) } | ForEach-Object { "$_=$($q.GetValue($_))" }) -join ' ')" } }
Step 'as Windows alone opens it' { Look '0000' '1-windows-alone'; Bags }
$path=((Dev '0001').Path -split '\\',2)[1]; "second: $path"
Step 'Tiles set, then opened' { & $ls explorer-icons tiles $path 2>&1 | Out-String; Look '0001' '2-tiles-set' 4 }
Step 'his own choice stays' { & $ls explorer-icons tiles $path 2>&1 | Out-String; Look '0001' '3-details-kept'; Bags }
Step 'logs' { Copy-Item C:\Windows\INF\setupapi.dev.log $out; Get-WinEvent -LogName 'Microsoft-Windows-DriverFrameworks-UserMode/Operational' -MaxEvents 60 -ErrorAction Ignore | Format-List TimeCreated,Id,Message | Out-File "$out\events.txt" -Encoding utf8 }
'DONE'; Stop-Transcript; Stop-Computer -Force
