# The test machine made afresh: this folder's own machine and disk taken away, then make.ps1. Needs administrator.
$ErrorActionPreference='Stop'; $d="$env:USERPROFILE\rp-wintest\vm"; $vm='RP icon test'
Start-Transcript "$d\fresh.log" -Force
try {
  $m=Get-VM $vm -ErrorAction Ignore
  if($m){
    if($m.State -ne 'Off'){ throw 'the test machine is running' }
    $disks=@(Get-VMHardDiskDrive $vm | Select-Object -Expand Path); if($disks.Count -ne 1 -or $disks[0] -ne "$d\test.vhdx"){ throw "not our disk: $disks" }
    Remove-VM $vm -Force
  }
  if(Test-Path "$d\test.vhdx"){ Remove-Item "$d\test.vhdx" -Force }
  'taken away'
} catch { "FRESH FAILED: $_"; Stop-Transcript; exit 1 }
Stop-Transcript; & "$d\make.ps1"
