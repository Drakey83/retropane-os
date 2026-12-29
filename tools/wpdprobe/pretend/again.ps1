# Runs the test machine again with the present payload; a second time with
# test signing on only if the pretend Axim didn't appear. Needs administrator.
$ErrorActionPreference='Stop'; $d="$env:USERPROFILE\rp-wintest"; $vhd="$d\vm\test.vhdx"; $vm='RP icon test'; $on=$false
Start-Transcript "$d\vm\host9.log" -Force
function Say($t){ "$(Get-Date -Format HH:mm:ss) $t" }
function Vol($k){ (Get-Partition -DiskNumber $k.Number | Get-Volume | Where-Object FileSystemLabel -eq 'RPTEST').DriveLetter }
try {
  if((Get-VM $vm).State -ne 'Off'){ throw 'the test machine is not off' }
  foreach($try in 1){
    $k=Mount-VHD $vhd -Passthru | Get-Disk; $on=$true; Start-Sleep 3; $L=Vol $k; if(-not $L){ throw 'its disk has no letter' }
    if(Test-Path "${L}:\rp\out"){ Remove-Item "${L}:\rp\out" -Recurse -Force }
    Copy-Item "$d\vm\payload\*" "${L}:\rp" -Recurse -Force
    'start "" /min powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\rp\inside.ps1' | Set-Content "${L}:\ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp\rp.cmd" -Encoding ASCII
    if($try -eq 2){
      Say 'second try: test signing on, secure boot off (test machine only)'
      $e=Get-Partition -DiskNumber $k.Number | Where-Object GptType -eq '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}'; $had=[bool][int]$e.DriveLetter; if(-not $had){ $e | Add-PartitionAccessPath -AssignDriveLetter; Start-Sleep 2; $e=$e | Get-Partition }; $b=$e.DriveLetter; if(-not [int]$b){ throw 'the start-up partition has no letter' }
      bcdedit /store "${b}:\EFI\Microsoft\Boot\BCD" /set '{default}' testsigning on | Out-Host
      Set-VMFirmware $vm -EnableSecureBoot Off
    }
    Dismount-VHD $vhd; $on=$false; Say "starting it, try $try"; Start-VM $vm; $t=Get-Date
    while((Get-VM $vm).State -ne 'Off'){ if((Get-Date)-$t -gt [TimeSpan]::FromMinutes(6)){ Say 'too long, turning it off'; Stop-VM $vm -TurnOff -Force; break }; Start-Sleep 3 }
    $k=Mount-VHD $vhd -ReadOnly -Passthru | Get-Disk; $on=$true; Start-Sleep 3; $L=Vol $k
    New-Item -ItemType Directory -Force "$d\out\try$try" | Out-Null; Copy-Item "${L}:\rp\out\*" "$d\out\try$try" -Recurse -Force; Dismount-VHD $vhd; $on=$false
    if(Test-Path "$d\out\try$try\device.txt"){ Say "the pretend Axim appeared, try $try"; break }
  }
  Say 'HOST DONE'
} catch { Say "HOST FAILED: $_"; $_.ScriptStackTrace } finally { if($on){ Dismount-VHD $vhd -ErrorAction Ignore }; Stop-Transcript }
