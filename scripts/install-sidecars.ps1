$ErrorActionPreference = "Stop"

$ProjectDirectory = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$BinaryDirectory = Join-Path $ProjectDirectory "src-tauri\binaries"
$TargetTriple = "x86_64-pc-windows-msvc"
$TemporaryDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ("clipharbor-" + [System.Guid]::NewGuid().ToString())

New-Item -ItemType Directory -Force -Path $BinaryDirectory | Out-Null
New-Item -ItemType Directory -Force -Path $TemporaryDirectory | Out-Null

try {
    $YtDlpDestination = Join-Path $BinaryDirectory "yt-dlp-$TargetTriple.exe"
    Invoke-WebRequest "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe" -OutFile $YtDlpDestination

    $DenoArchive = Join-Path $TemporaryDirectory "deno.zip"
    Invoke-WebRequest "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip" -OutFile $DenoArchive
    Expand-Archive -Path $DenoArchive -DestinationPath (Join-Path $TemporaryDirectory "deno")
    Copy-Item (Join-Path $TemporaryDirectory "deno\deno.exe") (Join-Path $BinaryDirectory "deno-$TargetTriple.exe") -Force

    $FfmpegArchive = Join-Path $TemporaryDirectory "ffmpeg.zip"
    Invoke-WebRequest "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip" -OutFile $FfmpegArchive
    Expand-Archive -Path $FfmpegArchive -DestinationPath $TemporaryDirectory
    $FfmpegExecutable = Get-ChildItem -Path $TemporaryDirectory -Recurse -Filter "ffmpeg.exe" | Select-Object -First 1
    $FfprobeExecutable = Get-ChildItem -Path $TemporaryDirectory -Recurse -Filter "ffprobe.exe" | Select-Object -First 1
    if (-not $FfmpegExecutable -or -not $FfprobeExecutable) {
        throw "FFmpeg 压缩包中未找到 ffmpeg.exe 或 ffprobe.exe。"
    }
    Copy-Item $FfmpegExecutable.FullName (Join-Path $BinaryDirectory "ffmpeg-$TargetTriple.exe") -Force
    Copy-Item $FfprobeExecutable.FullName (Join-Path $BinaryDirectory "ffprobe-$TargetTriple.exe") -Force
    Write-Host "已准备 Windows x64 的 yt-dlp、Deno、FFmpeg 和 FFprobe。"
}
finally {
    if (Test-Path $TemporaryDirectory) {
        Remove-Item -Recurse -Force $TemporaryDirectory
    }
}
