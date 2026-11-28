use crate::{
    binaries,
    models::{DownloadRequest, TaskProgress},
    parser,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex as StdMutex,
    },
    time::Instant,
};
use tauri::Emitter;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::{mpsc, Mutex},
    time::{sleep, Duration},
};

#[derive(Clone, Default)]
pub struct TaskRegistry {
    tasks: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    children: Arc<Mutex<HashMap<String, Vec<u32>>>>,
    publish: Arc<Mutex<()>>,
}

impl TaskRegistry {
    pub async fn cancel(&self, task_id: &str) -> Result<(), String> {
        let tasks = self.tasks.lock().await;
        let flag = tasks
            .get(task_id)
            .ok_or_else(|| "没有找到正在运行的下载任务。".to_string())?;
        flag.store(true, Ordering::SeqCst);
        drop(tasks);
        // The download loop only notices the flag every few seconds while a
        // fragment is transferring, so stop the process itself right away.
        if let Some(pids) = self.children.lock().await.remove(task_id) {
            for pid in pids {
                terminate_process_tree(pid).await;
            }
        }
        Ok(())
    }

    pub(crate) async fn register(&self, task_id: &str) -> Result<Arc<AtomicBool>, String> {
        let mut tasks = self.tasks.lock().await;
        if tasks.contains_key(task_id) || !valid_task_id(task_id) {
            return Err("下载任务标识无效或已经存在。".to_string());
        }
        let flag = Arc::new(AtomicBool::new(false));
        tasks.insert(task_id.to_string(), flag.clone());
        Ok(flag)
    }

    pub(crate) async fn remove(&self, task_id: &str) {
        self.tasks.lock().await.remove(task_id);
        self.children.lock().await.remove(task_id);
    }

    pub(crate) async fn track(&self, task_id: &str, pid: u32) {
        self.children
            .lock()
            .await
            .entry(task_id.to_string())
            .or_default()
            .push(pid);
    }
}

async fn terminate_process_tree(pid: u32) {
    #[cfg(unix)]
    {
        let pid_str = pid.to_string();
        let _ = Command::new("pkill")
            .args(["-TERM", "-P", &pid_str])
            .status()
            .await;
        let _ = Command::new("kill")
            .args(["-TERM", &pid_str])
            .status()
            .await;
    }
    #[cfg(windows)]
    {
        let _ = Command::from(binaries::background_command("taskkill"))
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status()
            .await;
    }
}

fn valid_task_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

fn emit_progress(
    app: &tauri::AppHandle,
    task_id: &str,
    phase: &str,
    percent: Option<f64>,
    message: impl Into<String>,
) {
    let _ = app.emit(
        "task-progress",
        TaskProgress {
            task_id: task_id.to_string(),
            phase: phase.to_string(),
            percent,
            speed: None,
            eta: None,
            message: message.into(),
            output_path: None,
            subtitle_path: None,
            downloaded_bytes: None,
            total_bytes: None,
            current_filename: None,
            item_index: None,
            item_total: None,
            completed_count: None,
            failed_count: None,
        },
    );
}

fn emit_download_progress(app: &tauri::AppHandle, task_id: &str, detail: DownloadLine) {
    let _ = app.emit(
        "task-progress",
        TaskProgress {
            task_id: task_id.to_string(),
            phase: "downloading".to_string(),
            percent: Some(detail.percent),
            speed: detail.speed,
            eta: detail.eta,
            message: "正在从 YouTube 下载媒体文件…".to_string(),
            output_path: None,
            subtitle_path: None,
            downloaded_bytes: detail.downloaded_bytes,
            total_bytes: detail.total_bytes,
            current_filename: detail.filename,
            item_index: None,
            item_total: None,
            completed_count: None,
            failed_count: None,
        },
    );
}

fn selected_height(request: &DownloadRequest) -> Result<u32, String> {
    if request.available_heights.is_empty() {
        return Err("没有找到可下载的画质。".to_string());
    }
    let maximum = *request.available_heights.iter().max().unwrap_or(&0);
    if request.quality == "best" {
        return Ok(maximum);
    }
    let target = request
        .quality
        .parse::<u32>()
        .map_err(|_| "画质选项无效。".to_string())?;
    Ok(request
        .available_heights
        .iter()
        .copied()
        .filter(|height| *height <= target)
        .max()
        .unwrap_or_else(|| *request.available_heights.iter().min().unwrap_or(&maximum)))
}

pub(crate) fn sanitize_filename(title: &str) -> String {
    let forbidden = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let mut result: String = title
        .chars()
        .filter(|character| !character.is_control())
        .map(|character| {
            if forbidden.contains(&character) {
                ' '
            } else {
                character
            }
        })
        .collect();
    result = result.split_whitespace().collect::<Vec<_>>().join(" ");
    result = result
        .trim_matches(|character| character == ' ' || character == '.')
        .to_string();
    result = result.chars().take(160).collect::<String>();
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if result.is_empty()
        || reserved
            .iter()
            .any(|name| result.eq_ignore_ascii_case(name))
    {
        "未命名视频".to_string()
    } else {
        result
    }
}

fn unique_base(directory: &Path, desired: &str, extension: &str) -> String {
    let base_exists = |base: &str| {
        let media_exists = directory.join(format!("{base}.{extension}")).exists();
        let prefix = format!("{base}.");
        let related_exists = std::fs::read_dir(directory).ok().is_some_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        });
        media_exists || related_exists
    };
    if !base_exists(desired) {
        return desired.to_string();
    }
    for index in 1..10_000 {
        let candidate = format!("{desired} ({index})");
        if !base_exists(&candidate) {
            return candidate;
        }
    }
    format!("{desired} (新文件)")
}

fn format_selector(height: u32, output_format: &str, direct_h264: bool) -> String {
    match output_format {
        "mp4" if direct_h264 => format!(
            "bestvideo[height={height}][vcodec^=avc1]+bestaudio[ext=m4a]/best[height={height}][vcodec^=avc1]"
        ),
        "mp4" | "mkv" => format!("bestvideo[height={height}]+bestaudio/best[height={height}]"),
        _ => "bestaudio/best".to_string(),
    }
}

fn download_error(stderr: &str, cancelled: bool) -> String {
    if cancelled {
        return "下载已取消。".to_string();
    }
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("no space left") || lower.contains("not enough space") {
        "可用磁盘空间不足，请更换保存位置或清理空间。".to_string()
    } else if lower.contains("permission denied") && !lower.contains("cookie") {
        "没有权限写入所选文件夹，请更换保存位置。".to_string()
    } else if lower.contains("cookie") || lower.contains("sign in") || lower.contains("login") {
        "浏览器登录状态无效或读取失败，请重新登录 YouTube 后重试。".to_string()
    } else if lower.contains("requested format is not available") {
        "所选画质暂时不可下载，请重新解析视频或改用其他画质。".to_string()
    } else if lower.contains("connection")
        || lower.contains("network")
        || lower.contains("timed out")
    {
        "下载时网络连接中断，请检查网络后重试。".to_string()
    } else {
        "下载处理失败。请重试；如果问题持续存在，请更新 yt-dlp。".to_string()
    }
}

async fn run_streaming_command<F>(
    mut command: Command,
    cancel: Arc<AtomicBool>,
    task: Option<(&TaskRegistry, String)>,
    mut on_line: F,
) -> Result<(bool, String), String>
where
    F: FnMut(bool, &str) + Send,
{
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|_| "无法启动媒体处理组件，请检查应用安装是否完整。".to_string())?;
    if let (Some(pid), Some((registry, task_id))) = (child.id(), task) {
        registry.track(&task_id, pid).await;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取处理进度。".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "无法读取处理日志。".to_string())?;
    let (sender, mut receiver) = mpsc::unbounded_channel::<(bool, String)>();

    let stdout_sender = sender.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = stdout_sender.send((false, line));
        }
    });
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = sender.send((true, line));
        }
    });

    let mut stderr_tail = Vec::new();
    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill().await;
            break child
                .wait()
                .await
                .map_err(|_| "无法结束下载任务。".to_string())?;
        }
        tokio::select! {
            line = receiver.recv() => {
                if let Some((is_stderr, text)) = line {
                    if is_stderr {
                        stderr_tail.push(text.clone());
                        if stderr_tail.len() > 30 { stderr_tail.remove(0); }
                    }
                    on_line(is_stderr, &text);
                } else {
                    break child.wait().await.map_err(|_| "无法读取下载任务状态。".to_string())?;
                }
            }
            _ = sleep(Duration::from_millis(100)) => {
                if let Some(status) = child.try_wait().map_err(|_| "无法读取下载任务状态。".to_string())? {
                    break status;
                }
            }
        }
    };

    while let Ok((is_stderr, text)) = receiver.try_recv() {
        if is_stderr {
            stderr_tail.push(text.clone());
            if stderr_tail.len() > 30 {
                stderr_tail.remove(0);
            }
        }
        on_line(is_stderr, &text);
    }
    Ok((status.success(), stderr_tail.join("\n")))
}

struct DownloadLine {
    percent: f64,
    speed: Option<String>,
    eta: Option<String>,
    downloaded_bytes: Option<u64>,
    total_bytes: Option<u64>,
    filename: Option<String>,
}

fn parse_download_line(line: &str) -> Option<DownloadLine> {
    let payload = line.strip_prefix("download:")?;
    let mut fields = payload.split('|');
    let percent = fields
        .next()?
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()?;
    let clean = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty() && *value != "NA")
            .map(ToString::to_string)
    };
    let speed = clean(fields.next());
    let eta = clean(fields.next());
    let number = |value: Option<&str>| value.and_then(|item| item.trim().parse::<u64>().ok());
    let downloaded_bytes = number(fields.next());
    let total = number(fields.next());
    let estimated = number(fields.next());
    let filename = clean(fields.next()).and_then(|path| {
        Path::new(&path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
    });
    Some(DownloadLine {
        percent,
        speed,
        eta,
        downloaded_bytes,
        total_bytes: total.or(estimated),
        filename,
    })
}

async fn locate_media(directory: &Path) -> Result<PathBuf, String> {
    let mut entries = tokio::fs::read_dir(directory)
        .await
        .map_err(|_| "无法读取临时下载文件。".to_string())?;
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|_| "无法读取临时下载文件。".to_string())?
    {
        let path = entry.path();
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ["mp4", "mkv", "webm", "mov", "m4a", "mp3"].contains(&extension.as_str()) {
            return Ok(path);
        }
    }
    Err("下载完成后没有找到媒体文件。".to_string())
}

async fn locate_subtitle(directory: &Path) -> Option<PathBuf> {
    let mut entries = tokio::fs::read_dir(directory).await.ok()?;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("srt"))
        {
            return Some(path);
        }
    }
    None
}

async fn transcode_mp4(
    app: &tauri::AppHandle,
    request: &DownloadRequest,
    source: &Path,
    destination: &Path,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    let ffmpeg = binaries::resolve_binary(app, "ffmpeg")
        .ok_or_else(|| "尚未找到 FFmpeg，无法转换兼容 MP4。".to_string())?;
    emit_progress(
        app,
        &request.task_id,
        "transcoding",
        Some(0.0),
        "正在转换为 H.264；4K 视频可能需要较长时间。电脑风扇加速属于正常现象。",
    );
    // VideoToolbox is far faster than software x264 on Apple Silicon and still
    // produces the H.264 + AAC the compatibility check requires. It only exists
    // on macOS, and a failure there falls back to libx264.
    if cfg!(target_os = "macos") {
        let hardware = transcode_once(
            app,
            request,
            &ffmpeg,
            source,
            destination,
            cancel.clone(),
            true,
        )
        .await;
        if hardware.is_ok() {
            return Ok(());
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("下载已取消。".to_string());
        }
        let _ = tokio::fs::remove_file(destination).await;
    }
    transcode_once(app, request, &ffmpeg, source, destination, cancel, false)
        .await
        .map_err(|stderr| {
            let _ = stderr;
            "视频已下载，但兼容 MP4 转换失败。请确认磁盘空间充足后重试。".to_string()
        })
}

async fn transcode_once(
    app: &tauri::AppHandle,
    request: &DownloadRequest,
    ffmpeg: &Path,
    source: &Path,
    destination: &Path,
    cancel: Arc<AtomicBool>,
    hardware: bool,
) -> Result<(), String> {
    let mut command = Command::from(binaries::background_command(ffmpeg));
    command
        .arg("-y")
        .arg("-i")
        .arg(source)
        .arg("-map")
        .arg("0:v:0")
        .arg("-map")
        .arg("0:a:0?");
    if hardware {
        command
            .arg("-c:v")
            .arg("h264_videotoolbox")
            .arg("-q:v")
            .arg("55")
            .arg("-allow_sw")
            .arg("1");
    } else {
        command
            .arg("-c:v")
            .arg("libx264")
            .arg("-preset")
            .arg("medium")
            .arg("-crf")
            .arg("18");
    }
    command
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-c:a")
        .arg("aac")
        .arg("-b:a")
        .arg("192k")
        .arg("-movflags")
        .arg("+faststart")
        .arg("-progress")
        .arg("pipe:1")
        .arg("-nostats")
        .arg(destination);
    let duration = request.duration.max(1.0);
    let app_handle = app.clone();
    let task_id = request.task_id.clone();
    let (success, stderr) = run_streaming_command(command, cancel.clone(), None, move |_, line| {
        if let Some(value) = line
            .strip_prefix("out_time_ms=")
            .and_then(|value| value.parse::<f64>().ok())
        {
            let percent = ((value / 1_000_000.0) / duration * 100.0).clamp(0.0, 99.0);
            emit_progress(
                &app_handle,
                &task_id,
                "transcoding",
                Some(percent),
                "正在转换为兼容 H.264…",
            );
        }
    })
    .await?;
    if success {
        Ok(())
    } else {
        Err(stderr)
    }
}

async fn verify_media(
    app: &tauri::AppHandle,
    request: &DownloadRequest,
    path: &Path,
) -> Result<(), String> {
    let ffprobe = binaries::resolve_binary(app, "ffprobe")
        .ok_or_else(|| "尚未找到 FFprobe，无法校验下载文件。".to_string())?;
    emit_progress(
        app,
        &request.task_id,
        "verifying",
        Some(98.0),
        "正在检查文件编码和音视频完整性…",
    );
    let output = Command::from(binaries::background_command(ffprobe))
        .arg("-v")
        .arg("error")
        .arg("-show_entries")
        .arg("stream=codec_type,codec_name")
        .arg("-of")
        .arg("json")
        .arg(path)
        .output()
        .await
        .map_err(|_| "无法启动文件校验组件。".to_string())?;
    if !output.status.success() {
        return Err("下载文件无法通过完整性校验。".to_string());
    }
    let json: Value =
        serde_json::from_slice(&output.stdout).map_err(|_| "无法识别文件校验结果。".to_string())?;
    let streams = json
        .get("streams")
        .and_then(Value::as_array)
        .ok_or_else(|| "下载文件不包含可播放的媒体流。".to_string())?;
    if request.output_format == "mp4" {
        let video_h264 = streams.iter().any(|stream| {
            stream.get("codec_type").and_then(Value::as_str) == Some("video")
                && stream.get("codec_name").and_then(Value::as_str) == Some("h264")
        });
        let audio_streams: Vec<_> = streams
            .iter()
            .filter(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("audio"))
            .collect();
        let audio_compatible = audio_streams.is_empty()
            || audio_streams
                .iter()
                .all(|stream| stream.get("codec_name").and_then(Value::as_str) == Some("aac"));
        if !video_h264 || !audio_compatible {
            return Err("兼容性校验失败：MP4 必须使用 H.264 视频和 AAC 音频。".to_string());
        }
    }
    Ok(())
}

async fn perform_download(
    app: &tauri::AppHandle,
    registry: &TaskRegistry,
    request: &DownloadRequest,
    cancel: Arc<AtomicBool>,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    parser::validate_youtube_url(request.url.trim())?;
    if !["mp4", "mkv", "mp3"].contains(&request.output_format.as_str()) {
        return Err("输出格式无效。".to_string());
    }
    let output_directory = PathBuf::from(&request.output_directory);
    if !output_directory.is_dir() {
        return Err("所选保存文件夹不存在，请重新选择。".to_string());
    }
    if binaries::resolve_binary(app, "ffmpeg").is_none()
        || binaries::resolve_binary(app, "ffprobe").is_none()
    {
        return Err("尚未找到 FFmpeg/FFprobe，无法合并、转换或校验媒体文件。".to_string());
    }

    let height = selected_height(request)?;
    let direct_h264 = request.output_format == "mp4" && request.h264_heights.contains(&height);
    let needs_transcode = request.output_format == "mp4" && !direct_h264;
    let effective_estimated = request.estimated_bytes.or_else(|| {
        if request.duration > 0.0 {
            let fallback_mb_per_sec = match request.output_format.as_str() {
                "mp3" => 0.04,
                _ => match height {
                    h if h >= 2160 => 3.5,
                    h if h >= 1080 => 1.2,
                    _ => 0.6,
                },
            };
            Some(
                (request.duration * fallback_mb_per_sec * 1024.0 * 1024.0)
                    .max(16.0 * 1024.0 * 1024.0) as u64,
            )
        } else {
            None
        }
    });
    if let Some(estimated) = effective_estimated {
        let multiplier = if needs_transcode { 3_u64 } else { 2_u64 };
        let required = estimated
            .saturating_mul(multiplier)
            .saturating_add(512 * 1024 * 1024);
        if fs2::available_space(&output_directory).is_ok_and(|available| available < required) {
            return Err(format!(
                "可用空间不足。下载与处理至少还需要约 {:.1} GB。",
                required as f64 / 1_073_741_824.0
            ));
        }
    }
    let final_extension = request.output_format.as_str();
    let safe_title = sanitize_filename(&format!(
        "{}{}",
        request.filename_prefix.as_deref().unwrap_or_default(),
        request.title
    ));
    let temporary = tempfile::Builder::new()
        .prefix(".clipharbor-")
        .tempdir_in(&output_directory)
        .map_err(|_| "无法在保存位置创建临时文件夹，请检查写入权限。".to_string())?;
    let temporary_directory = temporary.path();

    emit_progress(
        app,
        &request.task_id,
        "preparing",
        Some(0.0),
        format!("准备下载 {height}p 媒体流…"),
    );
    let mut use_browser = true;
    let (success, stderr) = loop {
        let mut command = binaries::yt_dlp_command(app)?;
        let _cookies = binaries::add_authentication_with(
            app,
            &mut command,
            request.browser.as_deref(),
            use_browser,
        )?;
        command
            .arg("--no-playlist")
            .arg("--no-overwrites")
            .arg("--newline")
            .arg("--progress")
            .arg("--progress-delta")
            .arg("0.5")
            .arg("--progress-template")
            .arg("download:download:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(info.filename)s")
            .arg("--ffmpeg-location")
            .arg(binaries::resolve_binary(app, "ffmpeg").unwrap_or_default())
            .arg("-o")
            .arg(temporary_directory.join("media.%(ext)s"));
        if let Some(limit) = request.speed_limit_kbps.filter(|value| *value > 0) {
            command.arg("--limit-rate").arg(format!("{limit}K"));
        }
        // A rate cap limits total throughput, so it can stay alongside fragment
        // concurrency instead of forcing a single connection. YouTube serves
        // each fragment from one connection, so more of them raise a single
        // video's speed well above what one connection gets.
        command.arg("--concurrent-fragments").arg("16");
        // The default formats are one file per stream, so extra connections do
        // nothing for them. The DASH variants are split into fragments and are
        // what actually gets faster with more connections.
        if request.output_format != "mp3" {
            command
                .arg("--extractor-args")
                .arg("youtube:formats=duplicate,dashy");
            if request.speed_limit_kbps.unwrap_or(0) == 0 && request.supports_http_fragments {
                command.arg("--abort-on-unavailable-fragments");
            }
        }
        binaries::add_javascript_runtime(app, &mut command);

        if let Some(subtitle) = request.subtitle.as_ref() {
            command
                .arg(if subtitle.automatic {
                    "--write-auto-subs"
                } else {
                    "--write-subs"
                })
                .arg("--sub-langs")
                .arg(&subtitle.language)
                .arg("--convert-subs")
                .arg("srt");
        }

        if request.output_format == "mp3" {
            command
                .arg("-f")
                .arg("bestaudio/best")
                .arg("-x")
                .arg("--audio-format")
                .arg("mp3")
                .arg("--audio-quality")
                .arg("0")
                .arg("--postprocessor-args")
                .arg("ExtractAudio+ffmpeg_o:-b:a 320k");
        } else {
            command
                .arg("-f")
                .arg(format_selector(height, &request.output_format, direct_h264))
                .arg("-N")
                .arg("4");
            command.arg("--merge-output-format").arg(if needs_transcode {
                "mkv"
            } else {
                &request.output_format
            });
        }
        command.arg(request.url.trim());

        let app_handle = app.clone();
        let task_id = request.task_id.clone();
        let last_emit = Arc::new(StdMutex::new(None::<Instant>));
        let (success, stderr) = run_streaming_command(
            command,
            cancel.clone(),
            Some((registry, request.task_id.clone())),
            move |_, line| {
            if let Some(mut detail) = parse_download_line(line) {
                detail.percent *= 0.9;
                let now = Instant::now();
                let mut last = last_emit
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let due = last.is_none_or(|previous| {
                    now.duration_since(previous) >= Duration::from_millis(300)
                }) || detail.percent >= 90.0;
                if due {
                    *last = Some(now);
                    emit_download_progress(&app_handle, &task_id, detail);
                }
            } else if line.starts_with("[Merger]") {
                emit_progress(&app_handle, &task_id, "merging", Some(91.0), "正在合并音视频流…");
            } else if line.starts_with("[SubtitlesConvertor]")
                || line.starts_with("[info] Writing video subtitles")
            {
                emit_progress(
                    &app_handle,
                    &task_id,
                    "subtitle",
                    Some(92.0),
                    "正在保存独立 SRT 字幕…",
                );
            }
        })
        .await?;
        // The chosen browser's cookie database can be unreadable. Drop just the
        // browser and try once more, which keeps a session saved by the
        // built-in login window.
        if !success && use_browser && parser::cookie_database_missing(&stderr) {
            use_browser = false;
            continue;
        }
        break (success, stderr);
    };

    if !success {
        return Err(download_error(&stderr, cancel.load(Ordering::SeqCst)));
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("下载已取消。".to_string());
    }

    let downloaded_media = locate_media(temporary_directory).await?;
    let ready_media = if needs_transcode {
        let converted = temporary_directory.join("converted.mp4");
        transcode_mp4(app, request, &downloaded_media, &converted, cancel.clone()).await?;
        converted
    } else {
        downloaded_media
    };
    verify_media(app, request, &ready_media).await?;

    // Choose and publish the final name together so concurrent tasks cannot overwrite it.
    let _publish = registry.publish.lock().await;
    if cancel.load(Ordering::SeqCst) {
        return Err("下载已取消。".to_string());
    }
    let final_base = unique_base(&output_directory, &safe_title, final_extension);
    let final_path = output_directory.join(format!("{final_base}.{final_extension}"));
    tokio::fs::rename(&ready_media, &final_path)
        .await
        .map_err(|_| "无法将下载文件移动到最终位置。".to_string())?;

    let final_subtitle = if let Some(subtitle) = request.subtitle.as_ref() {
        if let Some(source) = locate_subtitle(temporary_directory).await {
            let destination = output_directory.join(format!(
                "{final_base}.{}.srt",
                sanitize_filename(&subtitle.language)
            ));
            tokio::fs::rename(source, &destination)
                .await
                .map_err(|_| "视频已完成，但无法保存字幕文件。".to_string())?;
            Some(destination)
        } else {
            None
        }
    } else {
        None
    };

    Ok((final_path, final_subtitle))
}

pub async fn start_download(
    app: tauri::AppHandle,
    registry: TaskRegistry,
    request: DownloadRequest,
) -> Result<(), String> {
    let cancel = registry.register(&request.task_id).await?;
    let result = perform_download(&app, &registry, &request, cancel.clone()).await;
    registry.remove(&request.task_id).await;

    match result {
        Ok((output, subtitle)) => {
            let _ = app.emit(
                "task-progress",
                TaskProgress {
                    task_id: request.task_id,
                    phase: "completed".to_string(),
                    percent: Some(100.0),
                    speed: None,
                    eta: None,
                    message: "文件已完成并通过兼容性校验。".to_string(),
                    output_path: Some(output.to_string_lossy().to_string()),
                    subtitle_path: subtitle.map(|path| path.to_string_lossy().to_string()),
                    downloaded_bytes: None,
                    total_bytes: None,
                    current_filename: Some(
                        output
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string(),
                    ),
                    item_index: None,
                    item_total: None,
                    completed_count: None,
                    failed_count: None,
                },
            );
            Ok(())
        }
        Err(error) if cancel.load(Ordering::SeqCst) => {
            emit_progress(
                &app,
                &request.task_id,
                "cancelled",
                None,
                "下载已取消，临时文件已清理。",
            );
            Err(error)
        }
        Err(error) => {
            emit_progress(&app, &request.task_id, "failed", None, error.clone());
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_is_cross_platform_safe() {
        assert_eq!(sanitize_filename("A/B:C*D?"), "A B C D");
        assert_eq!(sanitize_filename("CON"), "未命名视频");
    }

    #[test]
    fn chooses_requested_or_best_height() {
        let base = DownloadRequest {
            task_id: "task-1".into(),
            url: "https://youtu.be/a".into(),
            title: "a".into(),
            output_directory: ".".into(),
            output_format: "mp4".into(),
            quality: "1080".into(),
            subtitle: None,
            browser: None,
            available_heights: vec![720, 1080, 2160],
            h264_heights: vec![1080],
            duration: 1.0,
            estimated_bytes: None,
            supports_http_fragments: false,
            filename_prefix: None,
            speed_limit_kbps: None,
        };
        assert_eq!(selected_height(&base).unwrap(), 1080);
        let best = DownloadRequest {
            quality: "best".into(),
            ..base
        };
        assert_eq!(selected_height(&best).unwrap(), 2160);
    }

    #[test]
    fn reads_a_yt_dlp_progress_line() {
        let detail = parse_download_line(
            "download:45.5%|1.2MiB/s|00:30|1024|4096|NA|/clips/media.mp4",
        )
        .expect("progress line");
        assert_eq!(detail.percent, 45.5);
        assert_eq!(detail.speed.as_deref(), Some("1.2MiB/s"));
        assert_eq!(detail.eta.as_deref(), Some("00:30"));
        assert_eq!(detail.downloaded_bytes, Some(1024));
        assert_eq!(detail.total_bytes, Some(4096));
        assert_eq!(detail.filename.as_deref(), Some("media.mp4"));
    }

    #[test]
    fn ignores_lines_that_are_not_progress() {
        assert!(parse_download_line("[download] Destination: media.mp4").is_none());
        assert!(parse_download_line("download:NA%|NA|NA|0|NA|NA|media.mp4").is_none());
    }

    #[test]
    fn format_selector_keeps_h264_when_available() {
        assert_eq!(
            format_selector(1080, "mp4", true),
            "bestvideo[height=1080][vcodec^=avc1]+bestaudio[ext=m4a]/best[height=1080][vcodec^=avc1]"
        );
        assert_eq!(
            format_selector(2160, "mkv", false),
            "bestvideo[height=2160]+bestaudio/best[height=2160]"
        );
        assert_eq!(format_selector(1080, "mp3", false), "bestaudio/best");
    }

    #[test]
    fn download_errors_stay_friendly() {
        assert_eq!(download_error("anything", true), "下载已取消。");
        assert!(download_error("No space left on device", false).contains("磁盘空间"));
        assert!(download_error("error: timed out", false).contains("网络"));
        assert!(download_error("something unexpected", false).contains("yt-dlp"));
    }

    #[test]
    fn duplicate_names_gain_a_suffix() {
        let directory = tempfile::tempdir().expect("temp dir");
        std::fs::write(directory.path().join("视频.mp4"), []).expect("seed file");
        assert_eq!(unique_base(directory.path(), "视频", "mp4"), "视频 (1)");
        std::fs::write(directory.path().join("视频 (1).mp4"), []).expect("second file");
        assert_eq!(unique_base(directory.path(), "视频", "mp4"), "视频 (2)");
        assert_eq!(
            unique_base(directory.path(), "另一个", "mp4"),
            "另一个"
        );
    }
}
