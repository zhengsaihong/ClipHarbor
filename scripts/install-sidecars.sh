#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
binary_dir="$project_dir/src-tauri/binaries"
target_triple=${1:-}

if [ -z "$target_triple" ]; then
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) target_triple="aarch64-apple-darwin" ;;
    Darwin-x86_64) target_triple="x86_64-apple-darwin" ;;
    Linux-x86_64) target_triple="x86_64-unknown-linux-gnu" ;;
    *) echo "暂不支持自动准备此平台的组件，请显式传入 Tauri target triple。" >&2; exit 1 ;;
  esac
fi

mkdir -p "$binary_dir"

case "$target_triple" in
  aarch64-apple-darwin|x86_64-apple-darwin)
    yt_dlp_url="https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
    if [ "$target_triple" = "aarch64-apple-darwin" ]; then
      deno_archive="deno-aarch64-apple-darwin.zip"
    else
      deno_archive="deno-x86_64-apple-darwin.zip"
    fi
    ;;
  x86_64-unknown-linux-gnu)
    yt_dlp_url="https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"
    ;;
  *)
    echo "此脚本暂未配置 $target_triple 的下载地址。" >&2
    exit 1
    ;;
esac

if ! "$binary_dir/yt-dlp-$target_triple" --version >/dev/null 2>&1; then
  curl -fL --retry 3 --progress-bar "$yt_dlp_url" -o "$binary_dir/yt-dlp-$target_triple"
  chmod +x "$binary_dir/yt-dlp-$target_triple"
fi

if [ "$target_triple" = "aarch64-apple-darwin" ] || [ "$target_triple" = "x86_64-apple-darwin" ]; then
  curl -fL --retry 3 --progress-bar "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp" -o "$binary_dir/yt-dlp.py"
  chmod +x "$binary_dir/yt-dlp.py"
fi

if ! "$binary_dir/deno-$target_triple" --version >/dev/null 2>&1; then
  case "$target_triple" in
    aarch64-apple-darwin|x86_64-apple-darwin)
      temporary_deno_dir=$(mktemp -d)
      curl -fL --retry 3 --progress-bar "https://github.com/denoland/deno/releases/latest/download/$deno_archive" -o "$temporary_deno_dir/deno.zip"
      unzip -q "$temporary_deno_dir/deno.zip" -d "$temporary_deno_dir"
      cp "$temporary_deno_dir/deno" "$binary_dir/deno-$target_triple"
      chmod +x "$binary_dir/deno-$target_triple"
      rm -rf "$temporary_deno_dir"
      ;;
  esac
fi

if "$binary_dir/ffmpeg-$target_triple" -version >/dev/null 2>&1 && "$binary_dir/ffprobe-$target_triple" -version >/dev/null 2>&1; then
  echo "已准备 yt-dlp、Deno、FFmpeg 和 FFprobe。"
elif command -v ffmpeg >/dev/null 2>&1 && command -v ffprobe >/dev/null 2>&1; then
  cp "$(command -v ffmpeg)" "$binary_dir/ffmpeg-$target_triple"
  cp "$(command -v ffprobe)" "$binary_dir/ffprobe-$target_triple"
  chmod +x "$binary_dir/ffmpeg-$target_triple" "$binary_dir/ffprobe-$target_triple"
  echo "已准备 yt-dlp、Deno、FFmpeg 和 FFprobe。"
elif [ "$target_triple" = "aarch64-apple-darwin" ] || [ "$target_triple" = "x86_64-apple-darwin" ]; then
  temporary_dir=$(mktemp -d)
  trap 'rm -rf "$temporary_dir"' EXIT INT TERM
  case "$target_triple" in
    aarch64-apple-darwin) ffmpeg_arch="arm64" ;;
    *) ffmpeg_arch="amd64" ;;
  esac
  curl -fL --retry 3 --progress-bar "https://ffmpeg.martin-riedl.de/redirect/latest/macos/$ffmpeg_arch/snapshot/ffmpeg.zip" -o "$temporary_dir/ffmpeg.zip"
  curl -fL --retry 3 --progress-bar "https://ffmpeg.martin-riedl.de/redirect/latest/macos/$ffmpeg_arch/snapshot/ffprobe.zip" -o "$temporary_dir/ffprobe.zip"
  unzip -q "$temporary_dir/ffmpeg.zip" -d "$temporary_dir/ffmpeg"
  unzip -q "$temporary_dir/ffprobe.zip" -d "$temporary_dir/ffprobe"
  cp "$temporary_dir/ffmpeg/ffmpeg" "$binary_dir/ffmpeg-$target_triple"
  cp "$temporary_dir/ffprobe/ffprobe" "$binary_dir/ffprobe-$target_triple"
  chmod +x "$binary_dir/ffmpeg-$target_triple" "$binary_dir/ffprobe-$target_triple"
  echo "已准备 yt-dlp、Deno、FFmpeg 和 FFprobe。"
else
  echo "已准备 yt-dlp。未检测到 FFmpeg；请安装后重新运行此脚本。" >&2
  exit 2
fi
