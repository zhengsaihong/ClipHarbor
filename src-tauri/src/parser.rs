use crate::{
    binaries,
    models::{
        ParseProgress, ParseRequest, ParseResult, PlaylistEntry, PlaylistInfo, SubtitleOption,
        VideoInfo,
    },
};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    process::Stdio,
};
use tauri::Emitter;
use tokio::{
    io::{AsyncRead, AsyncReadExt, BufReader},
    time::{timeout, Duration},
};
use url::Url;

pub fn validate_youtube_url(input: &str) -> Result<(), String> {
    let parsed = Url::parse(input)
        .map_err(|_| "这不是有效的网址，请重新粘贴 YouTube 视频链接。".to_string())?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("仅支持 HTTP 或 HTTPS 的 YouTube 视频链接。".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let is_youtube = host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com");
    if !is_youtube {
        return Err("仅支持 YouTube 视频或播放列表链接。".to_string());
    }
    Ok(())
}

fn is_playlist_url(input: &str) -> bool {
    let Ok(parsed) = Url::parse(input) else {
        return false;
    };
    parsed
        .query_pairs()
        .any(|(key, value)| key == "list" && !value.trim().is_empty())
}

fn is_channel_url(input: &str) -> bool {
    let Ok(parsed) = Url::parse(input) else {
        return false;
    };
    let path = parsed.path().trim_end_matches('/');
    path.starts_with("/@")
        || path.starts_with("/channel/")
        || path.starts_with("/c/")
        || path.starts_with("/user/")
        || path.ends_with("/videos")
        || path.ends_with("/shorts")
        || path.ends_with("/streams")
}

fn playlist_url(input: &str) -> String {
    let Ok(parsed) = Url::parse(input) else {
        return input.to_string();
    };
    parsed
        .query_pairs()
        .find_map(|(key, value)| {
            (key == "list").then(|| format!("https://www.youtube.com/playlist?list={value}"))
        })
        .unwrap_or_else(|| input.to_string())
}

fn canonical_video_url(input: &str) -> String {
    let Ok(parsed) = Url::parse(input) else {
        return input.to_string();
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host == "youtu.be" {
        if let Some(id) = parsed
            .path_segments()
            .and_then(|mut parts| parts.next())
            .filter(|id| !id.is_empty())
        {
            return format!("https://www.youtube.com/watch?v={id}");
        }
    }
    if parsed.path() == "/watch" {
        if let Some(id) = parsed
            .query_pairs()
            .find_map(|(key, value)| (key == "v").then(|| value.into_owned()))
        {
            return format!("https://www.youtube.com/watch?v={id}");
        }
    }
    if parsed.path().starts_with("/shorts/") {
        if let Some(id) = parsed
            .path_segments()
            .and_then(|mut parts| {
                parts.next();
                parts.next()
            })
            .filter(|id| !id.is_empty())
        {
            return format!("https://www.youtube.com/shorts/{id}");
        }
    }
    input.to_string()
}

fn friendly_error(stderr: &str, browser_enabled: bool) -> String {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("could not copy chrome cookie")
        || lower.contains("failed to decrypt")
        || lower.contains("permission denied") && lower.contains("cookie")
    {
        return "无法读取浏览器登录状态。请关闭浏览器后重试，或在 macOS 系统设置中允许 ClipHarbor 访问相关数据。".to_string();
    }
    if lower.contains("sign in to confirm")
        || lower.contains("not a bot")
        || lower.contains("login required")
        || lower.contains("cookies-from-browser")
    {
        return if browser_enabled {
            "YouTube 登录状态已失效，或当前账号没有访问权限。请重新登录 YouTube。".to_string()
        } else {
            "此视频需要登录后访问。请在设置中选择一个已经登录 YouTube 的浏览器。".to_string()
        };
    }
    if lower.contains("private video") || lower.contains("members-only") {
        return "这是受限视频，当前登录账号可能没有访问权限。".to_string();
    }
    if lower.contains("video unavailable") || lower.contains("video is not available") {
        return "此视频当前不可用，可能已删除、设为私密或限制了所在地区。".to_string();
    }
    if lower.contains("unsupported url") {
        return "这不是可识别的 YouTube 单视频链接。".to_string();
    }
    if lower.contains("timed out") || lower.contains("network") || lower.contains("connection") {
        return "暂时无法连接 YouTube，请检查网络后重试。".to_string();
    }
    if lower.contains("http error 403") || lower.contains("403: forbidden") {
        return "YouTube 拒绝了这次请求。请稍后重试；如果连续失败，请在设置里重新登录 YouTube。".to_string();
    }
    if lower.contains("requested format is not available") || lower.contains("no video formats") {
        return "没有拿到可下载的画质。请重试；如果仍然失败，请在设置里重新登录 YouTube。".to_string();
    }
    if let Some(detail) = stderr.lines().map(str::trim).find(|line| line.starts_with("ERROR:")) {
        let detail = detail.trim_start_matches("ERROR:").trim();
        if !detail.is_empty() {
            let detail: String = detail.chars().take(160).collect();
            return format!("无法读取视频信息：{detail}");
        }
    }
    "无法读取视频信息。请稍后重试；如果连续失败，请在设置里重新登录 YouTube。".to_string()
}

fn language_label(code: &str) -> String {
    let normalized = code.to_ascii_lowercase();
    if normalized == "zh-hans" || normalized == "zh-cn" || normalized == "zh" {
        "简体中文".to_string()
    } else if normalized == "zh-hant" || normalized == "zh-tw" || normalized == "zh-hk" {
        "繁体中文".to_string()
    } else if normalized == "en" || normalized.starts_with("en-") {
        "英文".to_string()
    } else if normalized == "ja" || normalized.starts_with("ja-") {
        "日文".to_string()
    } else if normalized == "ko" || normalized.starts_with("ko-") {
        "韩文".to_string()
    } else {
        code.to_string()
    }
}

fn subtitle_options(json: &Value) -> Vec<SubtitleOption> {
    let mut options = Vec::new();
    let mut manual_languages = BTreeSet::new();
    if let Some(subtitles) = json.get("subtitles").and_then(Value::as_object) {
        for language in subtitles.keys() {
            manual_languages.insert(language.clone());
            options.push(SubtitleOption {
                language: language.clone(),
                label: language_label(language),
                automatic: false,
            });
        }
    }
    if let Some(captions) = json.get("automatic_captions").and_then(Value::as_object) {
        for language in captions.keys() {
            if !manual_languages.contains(language) {
                options.push(SubtitleOption {
                    language: language.clone(),
                    label: language_label(language),
                    automatic: true,
                });
            }
        }
    }
    options.sort_by(|a, b| {
        let priority = |item: &SubtitleOption| match item.label.as_str() {
            "简体中文" => 0,
            "繁体中文" => 1,
            "英文" => 2,
            _ => 3,
        };
        priority(a)
            .cmp(&priority(b))
            .then_with(|| a.label.cmp(&b.label))
    });
    options
}

struct FormatAnalysis {
    available_heights: Vec<u32>,
    h264_heights: Vec<u32>,
    estimated_sizes: HashMap<String, u64>,
    supports_http_fragments: bool,
}

/// Reads heights, codecs and size estimates out of a yt-dlp JSON object.
fn analyze_formats(json: &Value) -> FormatAnalysis {
    let mut available_heights = BTreeSet::new();
    let mut h264_heights = BTreeSet::new();
    let mut video_sizes: HashMap<u32, u64> = HashMap::new();
    let mut largest_audio = 0_u64;
    let mut all_http_sizes_known = true;
    let mut has_large_http_stream = false;

    if let Some(formats) = json.get("formats").and_then(Value::as_array) {
        for format in formats {
            let vcodec = format
                .get("vcodec")
                .and_then(Value::as_str)
                .unwrap_or("none");
            let acodec = format
                .get("acodec")
                .and_then(Value::as_str)
                .unwrap_or("none");
            if matches!(
                format.get("protocol").and_then(Value::as_str),
                Some("http" | "https")
            ) && (vcodec != "none" || acodec != "none")
            {
                // yt-dlp's dashy mode only exposes HTTPS formats with an exact file size.
                let size = format.get("filesize").and_then(Value::as_u64).unwrap_or(0);
                all_http_sizes_known &= size > 0;
                has_large_http_stream |= size > 20 * 1024 * 1024;
            }
            let size = format
                .get("filesize")
                .or_else(|| format.get("filesize_approx"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if acodec != "none" && vcodec == "none" {
                largest_audio = largest_audio.max(size);
            }
            if vcodec == "none" {
                continue;
            }
            if let Some(height) = format
                .get("height")
                .and_then(Value::as_u64)
                .map(|value| value as u32)
            {
                available_heights.insert(height);
                if vcodec.starts_with("avc1") || vcodec.starts_with("h264") {
                    h264_heights.insert(height);
                }
                let current = video_sizes.entry(height).or_insert(0);
                *current = (*current).max(size);
            }
        }
    }

    let mut estimated_sizes = HashMap::new();
    for (height, size) in video_sizes {
        if size > 0 {
            estimated_sizes.insert(height.to_string(), size.saturating_add(largest_audio));
        }
    }
    if largest_audio > 0 {
        estimated_sizes.insert("audio".to_string(), largest_audio);
    }

    FormatAnalysis {
        available_heights: available_heights.into_iter().collect(),
        h264_heights: h264_heights.into_iter().collect(),
        estimated_sizes,
        supports_http_fragments: all_http_sizes_known
            && has_large_http_stream
            && json.get("live_status").and_then(Value::as_str) == Some("not_live"),
    }
}

pub(crate) fn cookie_database_missing(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("could not find") && lower.contains("cookie")
        || lower.contains("could not copy") && lower.contains("cookie")
        || lower.contains("failed to decrypt")
}

/// Reads one video. When the chosen browser's cookie database cannot be read,
/// the retry keeps the session saved by the built-in login window and only
/// gives up authentication when there is none.
pub async fn parse_video(
    app: &tauri::AppHandle,
    registry: Option<&crate::download::TaskRegistry>,
    request: ParseRequest,
) -> Result<VideoInfo, String> {
    match parse_video_once(app, registry, &request).await {
        Ok(video) => Ok(video),
        Err(ParseFailure::CookieStore) if !request.skip_auth && request.browser.is_some() => {
            let mut retry = request;
            retry.browser = None;
            retry.skip_auth =
                !binaries::embedded_cookies_path(app).is_some_and(|path| path.is_file());
            parse_video_once(app, registry, &retry)
                .await
                .map_err(ParseFailure::into_message)
        }
        Err(failure) => Err(failure.into_message()),
    }
}

enum ParseFailure {
    CookieStore,
    Message(String),
}

impl ParseFailure {
    fn into_message(self) -> String {
        match self {
            Self::CookieStore => "无法读取浏览器登录状态。请关闭浏览器后重试，或在 macOS 系统设置中允许 ClipHarbor 访问相关数据。".to_string(),
            Self::Message(message) => message,
        }
    }
}

async fn parse_video_once(
    app: &tauri::AppHandle,
    registry: Option<&crate::download::TaskRegistry>,
    request: &ParseRequest,
) -> Result<VideoInfo, ParseFailure> {
    validate_youtube_url(request.url.trim()).map_err(ParseFailure::Message)?;
    let mut command = binaries::yt_dlp_command(app).map_err(ParseFailure::Message)?;
    command
        .arg("--dump-single-json")
        .arg("--no-playlist")
        .arg("--skip-download")
        .arg("--no-warnings")
        .arg("--socket-timeout")
        .arg("20")
        .arg("--retries")
        .arg("2")
        .arg("--extractor-retries")
        .arg("2")
        .kill_on_drop(true);
    binaries::add_javascript_runtime(app, &mut command);
    let auth_enabled = !request.skip_auth
        && (request.browser.is_some()
            || binaries::embedded_cookies_path(app).is_some_and(|path| path.is_file()));
    let _cookies = if request.skip_auth {
        None
    } else {
        binaries::add_authentication(app, &mut command, request.browser.as_deref())
            .map_err(ParseFailure::Message)?
    };
    command
        .arg(canonical_video_url(request.url.trim()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let maximum_wait = if auth_enabled { 90 } else { 30 };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command
        .spawn()
        .map_err(|_| ParseFailure::Message("无法启动 yt-dlp，请检查应用安装是否完整。".to_string()))?;
    if let (Some(pid), Some(reg), Some(task_id)) = (child.id(), registry, request.task_id.as_deref()) {
        reg.track(task_id, pid).await;
    }
    let output = timeout(Duration::from_secs(maximum_wait), child.wait_with_output())
        .await
        .map_err(|_| {
            ParseFailure::Message(if auth_enabled {
                "读取视频信息超时。请检查网络和 YouTube 登录状态，然后重试。".to_string()
            } else {
                "YouTube 响应较慢或要求验证登录。请在设置中选择一个已登录 YouTube 的浏览器后重试。"
                    .to_string()
            })
        })?
        .map_err(|_| ParseFailure::Message("无法启动 yt-dlp，请检查应用安装是否完整。".to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(if cookie_database_missing(&stderr) {
            ParseFailure::CookieStore
        } else {
            ParseFailure::Message(friendly_error(&stderr, auth_enabled))
        });
    }
    let json: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
        ParseFailure::Message("视频信息格式无法识别，请更新 yt-dlp 后重试。".to_string())
    })?;

    if json
        .get("_type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "playlist")
    {
        return Err(ParseFailure::Message(
            "此链接是播放列表，请返回首页后重新解析该链接。".to_string(),
        ));
    }

    let analysis = analyze_formats(&json);
    if analysis.available_heights.is_empty() {
        return Err(ParseFailure::Message(
            "此链接没有可下载的视频画面。".to_string(),
        ));
    }

    Ok(VideoInfo {
        id: json
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        title: json
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("未命名视频")
            .to_string(),
        channel: json
            .get("channel")
            .or_else(|| json.get("uploader"))
            .and_then(Value::as_str)
            .unwrap_or("未知频道")
            .to_string(),
        duration: json.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
        thumbnail: json
            .get("thumbnail")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        available_heights: analysis.available_heights,
        h264_heights: analysis.h264_heights,
        subtitles: subtitle_options(&json),
        estimated_sizes: analysis.estimated_sizes,
        supports_http_fragments: analysis.supports_http_fragments,
    })
}

async fn parse_playlist(
    app: &tauri::AppHandle,
    request: ParseRequest,
) -> Result<PlaylistInfo, String> {
    let source_kind = if is_channel_url(request.url.trim()) {
        "channel"
    } else {
        "playlist"
    };
    let parse_id = request
        .parse_id
        .clone()
        .unwrap_or_else(|| "parse".to_string());
    let emit = |phase: &str,
                found_count: usize,
                total_count: Option<usize>,
                latest_title: Option<String>,
                message: String| {
        let _ = app.emit(
            "parse-progress",
            ParseProgress {
                parse_id: parse_id.clone(),
                phase: phase.to_string(),
                source_kind: source_kind.to_string(),
                found_count,
                total_count,
                latest_title,
                message,
            },
        );
    };
    emit(
        "connecting",
        0,
        None,
        None,
        if source_kind == "channel" {
            "正在连接 YouTube 并读取频道栏目…"
        } else {
            "正在连接 YouTube 并读取播放列表…"
        }
        .to_string(),
    );
    let mut command = binaries::yt_dlp_command(app)?;
    command
        .arg("--dump-single-json")
        .arg("--flat-playlist")
        .arg("--lazy-playlist")
        .arg("--yes-playlist")
        .arg("--skip-download")
        .arg("--no-warnings")
        .arg("--socket-timeout")
        .arg("20")
        .arg("--retries")
        .arg("1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    binaries::add_javascript_runtime(app, &mut command);
    let _cookies = if request.skip_auth {
        None
    } else {
        binaries::add_authentication(app, &mut command, request.browser.as_deref())?
    };
    command.arg(playlist_url(request.url.trim()));
    let mut child = command
        .spawn()
        .map_err(|_| "无法启动 yt-dlp，请检查应用安装是否完整。".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取频道识别结果。".to_string())?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| "无法读取频道识别日志。".to_string())?;
    let stderr_task = tokio::spawn(async move {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes).await;
        bytes
    });
    let mut stream = EntryStream::new(BufReader::new(stdout));
    let mut unavailable_count = 0;
    let mut entries = Vec::new();
    let mut collection_id = String::new();
    let mut collection_title = String::new();
    let mut collection_channel = String::new();
    let mut total_count = None;
    let mut interruption_message = None;
    let mut header_emitted = false;
    loop {
        let deadline = Duration::from_secs(if entries.is_empty() { 75 } else { 35 });
        let object = match stream.next_entry(deadline).await {
            Ok(object) => object,
            Err(()) if entries.is_empty() => {
                return Err("读取频道数据时连接中断。".to_string());
            }
            Err(()) => {
                interruption_message = Some(format!(
                    "后续条目读取中断，已保留识别到的 {} 个视频，可直接下载这些项目。",
                    entries.len()
                ));
                let _ = child.kill().await;
                break;
            }
        };
            if !header_emitted {
            if let Some(header) = stream.header() {
                let parsed_header = parse_header_fields(&header);
                collection_id = parsed_header.id.unwrap_or_default();
                collection_title = parsed_header.title.unwrap_or_else(|| {
                    if source_kind == "channel" {
                        "YouTube 频道".to_string()
                    } else {
                        "未命名播放列表".to_string()
                    }
                });
                collection_channel = parsed_header
                    .channel
                    .or(parsed_header.uploader)
                    .unwrap_or_else(|| "未知频道".to_string());
                total_count = parsed_header.playlist_count;
                emit(
                    "enumerating",
                    0,
                    total_count,
                    None,
                    format!("已识别：{collection_title}，正在读取条目…"),
                );
                header_emitted = true;
            }
        }
        let Some(object) = object else { break };
        let Ok(entry) = serde_json::from_str::<Value>(&object) else {
            continue;
        };
        let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
        let title = entry
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("不可用视频");
        let available = !id.is_empty()
            && entry.get("availability").and_then(Value::as_str) != Some("private")
            && title != "[Private video]"
            && title != "[Deleted video]";
        if !available {
            unavailable_count += 1;
        }
        let thumbnail = entry
            .get("thumbnail")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| {
                entry
                    .get("thumbnails")
                    .and_then(Value::as_array)
                    .and_then(|items| items.last())
                    .and_then(|item| item.get("url"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            });
        let analysis = analyze_formats(&entry);
        let parsed_entry = PlaylistEntry {
            id: id.to_string(),
            title: title.to_string(),
            url: if id.is_empty() {
                String::new()
            } else {
                format!("https://www.youtube.com/watch?v={id}")
            },
            channel: entry
                .get("channel")
                .or_else(|| entry.get("uploader"))
                .and_then(Value::as_str)
                .unwrap_or("未知频道")
                .to_string(),
            duration: entry.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
            thumbnail,
            index: entry
                .get("playlist_index")
                .and_then(Value::as_u64)
                .map(|value| value as usize)
                .unwrap_or(entries.len() + 1),
            available,
            available_heights: analysis.available_heights,
            h264_heights: analysis.h264_heights,
            subtitles: subtitle_options(&entry),
            estimated_sizes: analysis.estimated_sizes,
            supports_http_fragments: analysis.supports_http_fragments,
        };
        let latest = parsed_entry.title.clone();
        entries.push(parsed_entry);
        emit(
            "enumerating",
            entries.len(),
            total_count,
            Some(latest.clone()),
            format!("已找到 {} 个视频 · 最近识别：{latest}", entries.len()),
        );
    }
    let status = child
        .wait()
        .await
        .map_err(|_| "无法获取频道识别状态。".to_string())?;
    let stderr_bytes = stderr_task.await.unwrap_or_default();
    if !status.success() && interruption_message.is_none() {
        let reason = friendly_error(
            &String::from_utf8_lossy(&stderr_bytes),
            request.browser.is_some(),
        );
        if entries.is_empty() {
            return Err(reason);
        }
        interruption_message = Some(format!(
            "后续识别未能继续：{reason} 已保留前面的 {} 个视频，可直接下载。",
            entries.len()
        ));
    }
    if entries.iter().all(|entry| !entry.available) {
        return Err(if source_kind == "channel" {
            "这个频道栏目中没有可下载的视频。"
        } else {
            "这个播放列表中没有可下载的视频。"
        }
        .to_string());
    }
    let completion_message = interruption_message.clone().unwrap_or_else(|| {
        format!("识别完成，共读取 {} 个条目。", entries.len())
    });
    emit(
        "completed",
        entries.len(),
        interruption_message
            .is_none()
            .then(|| total_count.unwrap_or(entries.len())),
        entries.last().map(|entry| entry.title.clone()),
        completion_message,
    );
    let partial = interruption_message.is_some();
    Ok(PlaylistInfo {
        id: collection_id,
        title: collection_title,
        channel: collection_channel,
        thumbnail: entries.iter().find_map(|entry| entry.thumbnail.clone()),
        entries,
        unavailable_count,
        partial,
        interruption_message,
    })
}

pub async fn parse_media(
    app: &tauri::AppHandle,
    request: ParseRequest,
) -> Result<ParseResult, String> {
    validate_youtube_url(request.url.trim())?;
    let collection = is_playlist_url(request.url.trim()) || is_channel_url(request.url.trim());
    let run = |request: ParseRequest| async move {
        if collection {
            parse_playlist(app, request)
                .await
                .map(ParseResult::Playlist)
        } else {
            parse_video(app, None, request).await.map(ParseResult::Video)
        }
    };
    let mut public_request = request.clone();
    public_request.browser = None;
    public_request.skip_auth = true;
    match run(public_request).await {
        Ok(result) => Ok(result),
        Err(public_error) => {
            let embedded_available =
                binaries::embedded_cookies_path(app).is_some_and(|path| path.is_file());
            if request.browser.is_none() && !embedded_available {
                return Err(public_error);
            }
            if let Some(parse_id) = request.parse_id.as_ref() {
                let _ = app.emit(
                    "parse-progress",
                    ParseProgress {
                        parse_id: parse_id.clone(),
                        phase: "connecting".to_string(),
                        source_kind: if collection {
                            if is_channel_url(request.url.trim()) {
                                "channel"
                            } else {
                                "playlist"
                            }
                        } else {
                            "video"
                        }
                        .to_string(),
                        found_count: 0,
                        total_count: None,
                        latest_title: None,
                        message: "公开访问未成功，正在尝试本机已有的 YouTube 登录状态…".to_string(),
                    },
                );
            }
            run(request).await
        }
    }
}

/// Walks a JSON byte stream and returns each object of `entries` as soon as it
/// closes, so a playlist can report progress before yt-dlp finishes writing.
struct EntryStream<R> {
    reader: BufReader<R>,
    buffer: Vec<u8>,
    scan_from: usize,
    array_started: bool,
    depth: i32,
    object_start: Option<usize>,
    in_string: bool,
    escape: bool,
    done: bool,
}

impl<R: AsyncRead + Unpin> EntryStream<R> {
    fn new(reader: BufReader<R>) -> Self {
        Self {
            reader,
            buffer: Vec::new(),
            scan_from: 0,
            array_started: false,
            depth: 0,
            object_start: None,
            in_string: false,
            escape: false,
            done: false,
        }
    }

    fn header(&self) -> Option<String> {
        let entries_at = find_bytes(&self.buffer, b"\"entries\"")?;
        Some(String::from_utf8_lossy(&self.buffer[..entries_at]).to_string())
    }

    async fn next_entry(&mut self, deadline: Duration) -> Result<Option<String>, ()> {
        loop {
            if let Some(entry) = self.take_complete_entry() {
                return Ok(Some(entry));
            }
            if self.done {
                return Ok(None);
            }
            match timeout(deadline, self.reader.read_buf(&mut self.buffer)).await {
                Ok(Ok(0)) => self.done = true,
                Ok(Ok(_)) => {}
                Ok(Err(_)) | Err(_) => return Err(()),
            }
        }
    }

    fn take_complete_entry(&mut self) -> Option<String> {
        let bytes = &self.buffer[self.scan_from..];
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if self.in_string {
                if self.escape {
                    self.escape = false;
                } else if byte == b'\\' {
                    self.escape = true;
                } else if byte == b'"' {
                    self.in_string = false;
                }
                index += 1;
                continue;
            }
            match byte {
                b'"' => self.in_string = true,
                b'[' if !self.array_started && self.depth == 0 => {
                    if preceded_by_key(&self.buffer[..self.scan_from + index], b"\"entries\"") {
                        self.array_started = true;
                    }
                }
                b'{' if self.array_started => {
                    if self.depth == 0 {
                        self.object_start = Some(self.scan_from + index);
                    }
                    self.depth += 1;
                }
                b'}' if self.array_started && self.depth > 0 => {
                    self.depth -= 1;
                    if self.depth == 0 {
                        let start = self.object_start.take()?;
                        let end = self.scan_from + index;
                        let object =
                            String::from_utf8_lossy(&self.buffer[start..=end]).to_string();
                        self.scan_from = end + 1;
                        if self.scan_from > 256 * 1024 {
                            self.buffer.drain(..self.scan_from);
                            self.scan_from = 0;
                        }
                        return Some(object);
                    }
                }
                b']' if self.array_started && self.depth == 0 => {
                    self.done = true;
                    return None;
                }
                _ => {}
            }
            index += 1;
        }
        self.scan_from = self.buffer.len();
        None
    }
}

fn preceded_by_key(before: &[u8], key: &[u8]) -> bool {
    let tail = before
        .iter()
        .rev()
        .skip_while(|byte| byte.is_ascii_whitespace() || **byte == b':')
        .take(key.len())
        .copied()
        .collect::<Vec<_>>();
    tail.into_iter().rev().eq(key.iter().copied())
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[derive(Default)]
struct HeaderFields {
    id: Option<String>,
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    playlist_count: Option<usize>,
}

fn parse_header_fields(prefix_before_entries: &str) -> HeaderFields {
    let trimmed = prefix_before_entries.trim();
    if trimmed.is_empty() {
        return HeaderFields::default();
    }
    let wrapped = format!("{trimmed},\"entries\":[]}}");
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&wrapped) {
        let str_field = |key: &str| {
            map.get(key)
                .and_then(Value::as_str)
                .map(ToString::to_string)
        };
        let count_field = map
            .get("playlist_count")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok());
        return HeaderFields {
            id: str_field("id"),
            title: str_field("title"),
            channel: str_field("channel"),
            uploader: str_field("uploader"),
            playlist_count: count_field,
        };
    }

    HeaderFields {
        id: json_string_field(prefix_before_entries, "\"id\""),
        title: json_string_field(prefix_before_entries, "\"title\""),
        channel: json_string_field(prefix_before_entries, "\"channel\""),
        uploader: json_string_field(prefix_before_entries, "\"uploader\""),
        playlist_count: json_number_field(prefix_before_entries, "\"playlist_count\""),
    }
}

#[allow(dead_code)]
fn json_string_field(json: &str, key: &str) -> Option<String> {
    let start = json.find(key)? + key.len();
    let remainder = json[start..]
        .trim_start_matches(|character: char| character.is_whitespace() || character == ':');
    let quoted = remainder.strip_prefix('"')?;
    let mut escaped = false;
    let mut unicode: Option<String> = None;
    let mut value = String::new();
    for character in quoted.chars() {
        if let Some(digits) = unicode.as_mut() {
            digits.push(character);
            if digits.len() == 4 {
                let code = u32::from_str_radix(digits, 16).ok()?;
                value.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                unicode = None;
            }
        } else if escaped {
            escaped = false;
            match character {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                'b' => value.push('\u{0008}'),
                'f' => value.push('\u{000C}'),
                'u' => unicode = Some(String::new()),
                other => value.push(other),
            }
        } else if character == '\\' {
            escaped = true;
        } else if character == '"' {
            return Some(value);
        } else {
            value.push(character);
        }
    }
    None
}

#[allow(dead_code)]
fn json_number_field(json: &str, key: &str) -> Option<usize> {
    let start = json.find(key)? + key.len();
    let digits = json[start..]
        .trim_start_matches(|character: char| character.is_whitespace() || character == ':')
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_youtube_video_urls() {
        assert!(validate_youtube_url("https://www.youtube.com/watch?v=abc").is_ok());
        assert!(validate_youtube_url("https://youtu.be/abc").is_ok());
        assert!(validate_youtube_url("https://youtube.com/shorts/abc").is_ok());
    }

    #[test]
    fn rejects_non_youtube() {
        assert!(validate_youtube_url("https://example.com/watch?v=abc").is_err());
        assert!(validate_youtube_url("https://youtube.com/playlist?list=abc").is_ok());
    }

    #[test]
    fn recognizes_all_explicit_playlist_parameters() {
        assert!(is_playlist_url("https://youtube.com/playlist?list=PL123"));
        assert!(is_playlist_url(
            "https://youtube.com/watch?v=abc&list=PL123"
        ));
        assert!(is_playlist_url(
            "https://youtube.com/watch?v=abc&list=RDabc"
        ));
        assert!(is_playlist_url("https://youtu.be/abc?list=PL123"));
        assert!(!is_playlist_url("https://youtu.be/abc?t=10"));
        assert!(is_channel_url("https://youtube.com/@openai/videos"));
        assert!(is_channel_url("https://youtube.com/channel/UC123"));
    }

    #[test]
    fn removes_mix_and_tracking_parameters() {
        assert_eq!(
            canonical_video_url(
                "https://www.youtube.com/watch?v=abc123&list=RDabc123&start_radio=1"
            ),
            "https://www.youtube.com/watch?v=abc123"
        );
        assert_eq!(
            canonical_video_url("https://youtu.be/abc123?t=5"),
            "https://www.youtube.com/watch?v=abc123"
        );
    }

    #[test]
    fn friendly_errors_cover_the_common_failures() {
        assert!(friendly_error("ERROR: Sign in to confirm you're not a bot", false).contains("登录"));
        assert!(friendly_error("HTTP Error 403: Forbidden", true).contains("拒绝"));
        assert!(friendly_error("ERROR: Private video", true).contains("受限"));
        assert!(friendly_error("ERROR: totally unknown reason", false).contains("totally unknown"));
    }

    #[test]
    fn subtitle_languages_use_readable_labels() {
        assert_eq!(language_label("zh-Hans"), "简体中文");
        assert_eq!(language_label("zh-TW"), "繁体中文");
        assert_eq!(language_label("en-US"), "英文");
        assert_eq!(language_label("ja"), "日文");
        assert_eq!(language_label("fr"), "fr");
    }

    #[test]
    fn format_analysis_reads_heights_codecs_and_sizes() {
        let json = serde_json::json!({
            "live_status": "not_live",
            "formats": [
                { "vcodec": "none", "acodec": "mp4a", "protocol": "https", "filesize": 1_000 },
                { "vcodec": "avc1", "acodec": "none", "height": 1080, "protocol": "https", "filesize": 30_000_000 },
                { "vcodec": "vp9", "acodec": "none", "height": 2160, "protocol": "https", "filesize": 80_000_000 }
            ]
        });
        let analysis = analyze_formats(&json);
        assert_eq!(analysis.available_heights, vec![1080, 2160]);
        assert_eq!(analysis.h264_heights, vec![1080]);
        assert_eq!(analysis.estimated_sizes.get("1080"), Some(&30_001_000));
        assert_eq!(analysis.estimated_sizes.get("2160"), Some(&80_001_000));
        assert_eq!(analysis.estimated_sizes.get("audio"), Some(&1_000));
        assert!(analysis.supports_http_fragments);
    }

    #[tokio::test]
    async fn entry_stream_yields_entries_as_they_arrive() {
        let payload = br#"{"id":"PL1","title":"List \"A\"","channel":"Chan","playlist_count":2,"entries":[{"id":"a","title":"One {brace}"},{"id":"b","title":"Two"}]}"#;
        let mut stream = EntryStream::new(BufReader::new(&payload[..]));
        let first = stream
            .next_entry(Duration::from_secs(2))
            .await
            .expect("read")
            .expect("first entry");
        assert!(first.contains("\"id\":\"a\""));
        let header = stream.header().expect("header");
        assert_eq!(json_string_field(&header, "\"title\"").as_deref(), Some("List \"A\""));
        assert_eq!(
            json_string_field("{\"title\":\"611 Worship \\u656c\\u62dc Moments\"}", "\"title\"").as_deref(),
            Some("611 Worship 敬拜 Moments")
        );
        assert_eq!(json_number_field(&header, "\"playlist_count\""), Some(2));
        let second = stream
            .next_entry(Duration::from_secs(2))
            .await
            .expect("read")
            .expect("second entry");
        assert!(second.contains("\"id\":\"b\""));
        assert!(stream
            .next_entry(Duration::from_secs(2))
            .await
            .expect("read")
            .is_none());
    }
}
