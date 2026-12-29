# Builds the test Windows offline, runs it once, brings the pictures back.
# Needs administrator. Touches only this folder and one Hyper-V machine, "RP icon test".
$ErrorActionPreference='Stop'; $d="$env:USERPROFILE\rp-wintest"; $iso="$d\iso\win11-eval.iso"; $vhd="$d\vm\test.vhdx"; $vm='RP icon test'
Start-Transcript "$d\vm\host.log" -Force
$isoOn=$false; $vhdOn=$false
function Say($t){ "$(Get-Date -Format HH:mm:ss) $t" }
try {
  if((Get-Item $iso).Length -ne 8225329152){ throw 'the Windows download is not whole' }
  if((Get-VM -Name $vm -ErrorAction Ignore) -or (Test-Path $vhd)){ throw 'a test machine is already there' }
  Say 'mounting the trial'; $i=Mount-DiskImage $iso -PassThru; $isoOn=$true; $src="$(($i|Get-Volume).DriveLetter):\sources"
  $wim=Get-ChildItem $src -Filter install.* | Select-Object -First 1; Get-WindowsImage -ImagePath $wim.FullName | Format-Table ImageIndex,ImageName | Out-String
  Say 'making its disk'; New-VHD $vhd -SizeBytes 64GB -Dynamic | Out-Null; $k=Mount-VHD $vhd -Passthru | Get-Disk; $vhdOn=$true
  Initialize-Disk $k.Number -PartitionStyle GPT
  Get-Partition -DiskNumber $k.Number -ErrorAction Ignore | Remove-Partition -Confirm:$false
  $e=New-Partition -DiskNumber $k.Number -Size 260MB -AssignDriveLetter; $e | Format-Volume -FileSystem FAT32 -Confirm:$false | Out-Null
  New-Partition -DiskNumber $k.Number -Size 16MB -GptType '{e3c9e316-0b5c-4db8-817d-f92df00215ae}' | Out-Null
  $w=New-Partition -DiskNumber $k.Number -UseMaximumSize -AssignDriveLetter; $w | Format-Volume -FileSystem NTFS -NewFileSystemLabel RPTEST -Confirm:$false | Out-Null
  $win="$($w.DriveLetter):"; $boot="$($e.DriveLetter):"; if($win.Length -ne 2 -or $boot.Length -ne 2){ throw "no drive letters: $win $boot" }
  Say "copying Windows onto it ($win)"; Expand-WindowsImage -ImagePath $wim.FullName -Index 1 -ApplyPath "$win\" | Out-Null
  bcdboot "$win\Windows" /s $boot /f UEFI; if($LASTEXITCODE){ throw 'bcdboot' }
  Set-Partition -DiskNumber $k.Number -PartitionNumber $e.PartitionNumber -GptType '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}'
  $pw=-join((48..57+65..90+97..122)|Get-Random -Count 20|ForEach-Object{[char]$_})
  New-Item -ItemType Directory -Force "$win\Windows\Panther","$win\rp" | Out-Null
  (Get-Content -Raw "$d\vm\unattend.xml").Replace('@PW@',$pw) | Set-Content "$win\Windows\Panther\unattend.xml" -Encoding UTF8
  Copy-Item "$d\vm\payload\*" "$win\rp" -Recurse
  Dismount-VHD $vhd; $vhdOn=$false; Dismount-DiskImage $iso | Out-Null; $isoOn=$false
  Say 'starting it (no network, low priority)'
  New-VM -Name $vm -Generation 2 -MemoryStartupBytes 6GB -VHDPath $vhd -Path "$d\vm" | Out-Null
  Get-VMNetworkAdapter -VMName $vm | Remove-VMNetworkAdapter
  Set-VM $vm -ProcessorCount 4 -StaticMemory -CheckpointType Disabled -AutomaticStartAction Nothing -AutomaticStopAction ShutDown
  Set-VMProcessor $vm -RelativeWeight 10
  Start-VM $vm; $t=Get-Date
  while((Get-VM $vm).State -ne 'Off'){ if((Get-Date)-$t -gt [TimeSpan]::FromMinutes(25)){ Say 'too long, turning it off'; Stop-VM $vm -TurnOff -Force; break }; Start-Sleep 5 }
  Say 'reading the pictures back'
  $k=Mount-VHD $vhd -ReadOnly -Passthru | Get-Disk; $vhdOn=$true; Start-Sleep 3
  $L=(Get-Partition -DiskNumber $k.Number | Get-Volume | Where-Object FileSystemLabel -eq 'RPTEST').DriveLetter
  New-Item -ItemType Directory -Force "$d\out" | Out-Null; Copy-Item "${L}:\rp\out\*" "$d\out" -Recurse -Force
  Say 'HOST DONE'
} catch { Say "HOST FAILED: $_"; $_.ScriptStackTrace }
finally { if($vhdOn){ Dismount-VHD $vhd -ErrorAction Ignore }; if($isoOn){ Dismount-DiskImage $iso -ErrorAction Ignore | Out-Null }; Stop-Transcript }
