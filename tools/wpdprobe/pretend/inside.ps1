# Runs inside the test Windows at sign-in, then shuts it down. R66, ADR-0037 L-A.
$ErrorActionPreference='Continue'; $out='C:\rp\out'; New-Item -ItemType Directory -Force $out | Out-Null
Start-Transcript "$out\log.txt"
function Step($name,[scriptblock]$b){ "== $name"; try{ . $b }catch{ "FAILED $name : $($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))" } }
$n=0; while(-not (Get-Process explorer -ErrorAction Ignore) -and $n -lt 90){ Start-Sleep 2; $n++ }; Start-Sleep 20
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
function Shot($name){ $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; $g=[Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0,0,0,0,$i.Size); $i.Save("$out\$name.png"); $g.Dispose(); $i.Dispose() }
Step 'desktop' { "build $([Environment]::OSVersion.Version) secure boot: $(try{Confirm-SecureBootUEFI}catch{$_.Exception.Message})"; bcdedit /enum '{current}' | Select-String 'testsigning'; Shot '0-desktop' }
# The free signing way: a certificate made on this PC, trusted by this PC only.
Step 'certificate' {
  $script:c=New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=RetroPane test, this PC only' -CertStoreLocation Cert:\LocalMachine\My
  Export-Certificate -Cert $script:c -FilePath "$out\rp.cer" | Out-Null
  "who: $(whoami) elevated: $(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrator'))"
  # Import-Certificate was refused for TrustedPublisher on 2026-12-26: three ways, each reported.
  foreach($s in 'Root','TrustedPublisher'){
    try{ $st=New-Object Security.Cryptography.X509Certificates.X509Store $s,'LocalMachine'; $st.Open('ReadWrite'); $st.Add((New-Object Security.Cryptography.X509Certificates.X509Certificate2 "$out\rp.cer")); $st.Close(); "$s by .NET: added" }catch{ "$s by .NET: $($_.Exception.Message)" }
    if(-not (Test-Path "Cert:\LocalMachine\$s\$($script:c.Thumbprint)")){ certutil -f -addstore $s "$out\rp.cer" | Out-String }
    "$s holds it: $(Test-Path "Cert:\LocalMachine\$s\$($script:c.Thumbprint)")"
    if($s -eq 'TrustedPublisher'){ $rk='HKLM:\SOFTWARE\Microsoft\SystemCertificates\TrustedPublisher'; if(Test-Path $rk){ Get-Acl $rk | Format-List Owner,AccessToString | Out-String }else{ 'no TrustedPublisher key' } }
  }
}
Step 'sign' { Set-AuthenticodeSignature -FilePath C:\rp\rpaxim.cat -Certificate $script:c -HashAlgorithm SHA256 | Format-List Status,StatusMessage | Out-String }
Step 'drop the key' { Remove-Item "Cert:\LocalMachine\My\$($script:c.Thumbprint)" -DeleteKey }
Step 'install' {
  C:\rp\devcon.exe remove '@ROOT\WPD\*' | Out-String
  $p=Start-Process C:\rp\devcon.exe -ArgumentList 'install','C:\rp\rpaxim.inf','Root\RP_PRETEND_AXIM' -PassThru -RedirectStandardOutput "$out\devcon.txt"
  if(-not $p.WaitForExit(25000)){
    'devcon waits on a prompt; answering Install'; Shot '1-install-asks'
    try{
      Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes; $A=[Windows.Automation.AutomationElement]
      $w=$A::RootElement.FindFirst('Children',(New-Object Windows.Automation.PropertyCondition $A::NameProperty,'Windows Security'))
      $b=$w.FindFirst('Descendants',(New-Object Windows.Automation.PropertyCondition $A::NameProperty,'Install'))
      $b.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); 'pressed Install'
    }catch{ "by automation: $($_.Exception.Message)"; $ws=New-Object -ComObject WScript.Shell; "found the box: $($ws.AppActivate('Windows Security'))"; Start-Sleep 1; [Windows.Forms.SendKeys]::SendWait('%i') }
    if(-not $p.WaitForExit(60000)){ 'still waiting'; Shot '1-install-stuck'; $p.Kill() }
  }
  Get-Content "$out\devcon.txt"; Start-Sleep 12
  Get-PnpDevice -Class WPD | Format-List FriendlyName,Status,Problem,InstanceId | Out-String
}
$sh=New-Object -ComObject Shell.Application; $dev=$null
Step 'find it' {
  $sh.Namespace(17).Items() | ForEach-Object { "in This PC: $($_.Name) | $($_.Path)" }
  $script:dev=$sh.Namespace(17).Items() | Where-Object { $_.Path -match 'root#' -or $_.Name -match 'Axim' } | Select-Object -First 1
}
if($dev){
  'yes' | Out-File "$out\device.txt"
  Step 'storages' { $dev.GetFolder.Items() | ForEach-Object { "storage: $($_.Name)" } }
  Step 'probe' { Add-Type -TypeDefinition (Get-Content -Raw C:\rp\ShellIcon.cs); [ShellIcon]::Run($dev.Path); Copy-Item "$env:TEMP\rp-icon-*" $out }
  foreach($look in 1,0){ $nm=('dark','light')[$look]
    Step "look $nm" {
      $k='HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'; Set-ItemProperty $k AppsUseLightTheme $look; Set-ItemProperty $k SystemUsesLightTheme $look
      $dev.InvokeVerb(); Start-Sleep 10; Shot "2-$nm-first-look"
      $w=@($sh.Windows())[-1]; "window: $($w.LocationName)"
      foreach($v in @(@(6,48,'tiles'),@(1,96,'large'),@(1,256,'extra-large'),@(4,16,'details'))){ Step "view $($v[2])" { $w.Document.CurrentViewMode=$v[0]; if($v[0] -eq 1){$w.Document.IconSize=$v[1]}; Start-Sleep 4; Shot "3-$nm-$($v[2])" } }
      $w.Quit(); Start-Sleep 2
    } }
}
Step 'this pc' { $sh.Open(17); Start-Sleep 7; Shot '4-this-pc' }
Step 'logs' { Copy-Item C:\Windows\INF\setupapi.dev.log $out; Get-WinEvent -LogName 'Microsoft-Windows-DriverFrameworks-UserMode/Operational','System' -MaxEvents 80 -ErrorAction Ignore | Where-Object { $_.Message -match 'UMDF|WUDF|rpaxim' } | Format-List TimeCreated,Id,Message | Out-File "$out\events.txt" }
'DONE'; Stop-Transcript; Stop-Computer -Force
