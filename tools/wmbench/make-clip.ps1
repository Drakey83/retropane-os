# The video decoders' clip (R1151, docs/drivers/video.toml), made on the PC
# from ffmpeg's own test pictures, nobody's film: 30 s, 320 x 240, 30
# pictures a second, 500 kbit/s, a quiet 440 Hz tone. The same pictures twice:
#
#   target/wmbench/clip.wmv   WMV9, what Dell's 2700G decoder takes
#   target/wmbench/clip.avi   MPEG-4, what ours takes
#   target/wmbench/clip-mute.wmv and .avi   the same with no sound, so nothing
#                             paces them: the decoders flat out (rp-wmrest;
#                             rp-film built with RP_FILM=clip)
#
#   powershell -ExecutionPolicy Bypass -File tools/wmbench/make-clip.ps1
$ErrorActionPreference = "Stop"
$out = Join-Path (Get-Location) "target\wmbench"
New-Item -ItemType Directory -Force $out | Out-Null
$src = "$out\clip-master.mp4"
$pic = @("-f", "lavfi", "-i", "mandelbrot=size=320x240:rate=30:end_scale=0.002", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100", "-t", "30", "-af", "volume=0.1", "-ac", "2")
$ErrorActionPreference = "Continue" # (ffmpeg says its progress on stderr)
& ffmpeg -hide_banner -loglevel error -y @pic -c:v libx264 -crf 8 -pix_fmt yuv420p -c:a aac $src
if ($LASTEXITCODE) { throw "no master" }
& ffmpeg -hide_banner -loglevel error -y -i $src -c:v mpeg4 -b:v 500k -g 30 -bf 0 -c:a libmp3lame -b:a 128k "$out\clip.avi"
if ($LASTEXITCODE) { throw "no clip.avi" }
& ffmpeg -hide_banner -loglevel error -y -i "$out\clip.avi" -c:v copy -an "$out\clip-mute.avi"
if ($LASTEXITCODE) { throw "no clip-mute.avi" }
$ErrorActionPreference = "Stop"

# WMV9 only Windows makes: its own transcoder.
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
[void][Windows.Media.Transcoding.MediaTranscoder, Windows.Media, ContentType = WindowsRuntime]
[void][Windows.Media.MediaProperties.MediaEncodingProfile, Windows.Media, ContentType = WindowsRuntime]
$ext = [WindowsRuntimeSystemExtensions].GetMethods()
$asOp = ($ext | Where-Object { $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
$asAct = ($ext | Where-Object { $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncActionWithProgress`1' })[0]
function Wait-Op($op, $type) { $t = $asOp.MakeGenericMethod($type).Invoke($null, @($op)); $t.Wait(); $t.Result }
$from = Wait-Op ([Windows.Storage.StorageFile]::GetFileFromPathAsync($src)) ([Windows.Storage.StorageFile])
$dir = Wait-Op ([Windows.Storage.StorageFolder]::GetFolderFromPathAsync($out)) ([Windows.Storage.StorageFolder])
$to = Wait-Op ($dir.CreateFileAsync("clip.wmv", [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) ([Windows.Storage.StorageFile])
$p = [Windows.Media.MediaProperties.MediaEncodingProfile]::CreateWmv([Windows.Media.MediaProperties.VideoEncodingQuality]::Qvga)
$p.Video.Width = 320; $p.Video.Height = 240; $p.Video.Bitrate = 500000
$p.Video.FrameRate.Numerator = 30; $p.Video.FrameRate.Denominator = 1
# the kinds Windows Mobile 5's player knows: WMV9 main profile and plain WMA
# (Windows' own choice here, WVC1 and WMA Pro, is newer than it)
$p.Video.Subtype = "WMV3"
$p.Audio.Subtype = "WMA8"; $p.Audio.SampleRate = 44100; $p.Audio.ChannelCount = 2; $p.Audio.Bitrate = 128016
$t = New-Object Windows.Media.Transcoding.MediaTranscoder
$ready = Wait-Op ($t.PrepareFileTranscodeAsync($from, $to, $p)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
if (-not $ready.CanTranscode) { throw "Windows can't make the WMV9: $($ready.FailureReason)" }
$asAct.MakeGenericMethod([double]).Invoke($null, @($ready.TranscodeAsync())).Wait()
$to = Wait-Op ($dir.CreateFileAsync("clip-mute.wmv", [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) ([Windows.Storage.StorageFile])
$p.Audio = $null
$ready = Wait-Op ($t.PrepareFileTranscodeAsync($from, $to, $p)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
if (-not $ready.CanTranscode) { throw "Windows can't make the silent WMV9: $($ready.FailureReason)" }
$asAct.MakeGenericMethod([double]).Invoke($null, @($ready.TranscodeAsync())).Wait()
Get-Item "$out\clip.wmv", "$out\clip.avi", "$out\clip-mute.wmv", "$out\clip-mute.avi" | ForEach-Object { "$($_.Name) $($_.Length) bytes" }
