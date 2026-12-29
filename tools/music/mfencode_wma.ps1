# Writes WMA files with Windows' own encoder, part of Windows, from a WAV file
# of our own: what our decoder is held to (tools/video/compare_wma.py). Every
# kind it offers for each rate and channel count, unless -List only says them.
#
#   powershell -NoProfile -File tools/music/mfencode_wma.ps1 <in.wav> <out folder> <rate:channels:kbit/s> ...
param([string]$In, [string]$Out, [Parameter(ValueFromRemainingArguments = $true)][string[]]$Kinds)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFolder, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Media.Transcoding.MediaTranscoder, Windows.Media, ContentType = WindowsRuntime]
$null = [Windows.Media.MediaProperties.MediaEncodingProfile, Windows.Media, ContentType = WindowsRuntime]
$tasks = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 }
$one = $tasks | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
$progress = $tasks | Where-Object { $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncActionWithProgress`1' } | Select-Object -First 1
function Wait-Result($op, $type) { $t = $one.MakeGenericMethod($type).Invoke($null, @($op)); $t.Wait(); $t.Result }
$file = [Windows.Storage.StorageFile]
$from = Wait-Result ($file::GetFileFromPathAsync((Resolve-Path $In).Path)) $file
$folder = Wait-Result ([Windows.Storage.StorageFolder]::GetFolderFromPathAsync((Resolve-Path $Out).Path)) ([Windows.Storage.StorageFolder])
foreach ($kind in $Kinds) {
    $rate, $channels, $speed = $kind.Split(':') | ForEach-Object { [uint32]$_ }
    $name = "win-$rate-$channels-$speed.wma"
    try {
        $to = Wait-Result ($folder.CreateFileAsync($name, [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) $file
        $profile = [Windows.Media.MediaProperties.MediaEncodingProfile]::CreateWma([Windows.Media.MediaProperties.AudioEncodingQuality]::High)
        $profile.Audio = [Windows.Media.MediaProperties.AudioEncodingProperties]::CreateWma($rate, $channels, $speed * 1000)
        $profile.Audio.Subtype = "WMA8"
        $ready = Wait-Result ((New-Object Windows.Media.Transcoding.MediaTranscoder).PrepareFileTranscodeAsync($from, $to, $profile)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
        if (-not $ready.CanTranscode) { "$name no: $($ready.FailureReason)"; continue }
        $progress.MakeGenericMethod([double]).Invoke($null, @($ready.TranscodeAsync())).Wait()
        "$name ok"
    }
    catch { "$name no: $($_.Exception.InnerException.Message)$($_.Exception.Message)" }
}
