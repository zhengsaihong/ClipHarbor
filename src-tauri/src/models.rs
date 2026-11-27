use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseRequest {
    pub url: String,
    pub browser: Option<String>,
    #[serde(default)]
    pub parse_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub skip_auth: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParseProgress {
    pub parse_id: String,
    pub phase: String,
    pub source_kind: String,
    pub found_count: usize,
    pub total_count: Option<usize>,
    pub latest_title: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleOption {
    pub language: String,
    pub label: String,
    pub automatic: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub thumbnail: Option<String>,
    pub available_heights: Vec<u32>,
    pub h264_heights: Vec<u32>,
    pub subtitles: Vec<SubtitleOption>,
    pub estimated_sizes: HashMap<String, u64>,
    pub supports_http_fragments: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub channel: String,
    pub duration: f64,
    pub thumbnail: Option<String>,
    pub index: usize,
    pub available: bool,
    /// Present when the listing pass already fetched formats, so the download
    /// can start without a second full metadata request.
    #[serde(default)]
    pub available_heights: Vec<u32>,
    #[serde(default)]
    pub h264_heights: Vec<u32>,
    #[serde(default)]
    pub subtitles: Vec<SubtitleOption>,
    #[serde(default)]
    pub estimated_sizes: HashMap<String, u64>,
    #[serde(default)]
    pub supports_http_fragments: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: Option<String>,
    pub entries: Vec<PlaylistEntry>,
    pub unavailable_count: usize,
    pub partial: bool,
    pub interruption_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "camelCase")]
pub enum ParseResult {
    Video(VideoInfo),
    Playlist(PlaylistInfo),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub task_id: String,
    pub url: String,
    pub title: String,
    pub output_directory: String,
    pub output_format: String,
    pub quality: String,
    pub subtitle: Option<SubtitleOption>,
    pub browser: Option<String>,
    pub available_heights: Vec<u32>,
    pub h264_heights: Vec<u32>,
    pub duration: f64,
    pub estimated_bytes: Option<u64>,
    pub supports_http_fragments: bool,
    #[serde(default)]
    pub filename_prefix: Option<String>,
    #[serde(default)]
    pub speed_limit_kbps: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgress {
    pub task_id: String,
    pub phase: String,
    pub percent: Option<f64>,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub message: String,
    pub output_path: Option<String>,
    pub subtitle_path: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub current_filename: Option<String>,
    pub item_index: Option<usize>,
    pub item_total: Option<usize>,
    pub completed_count: Option<usize>,
    pub failed_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInfo {
    pub output_directory: String,
    pub browsers: Vec<String>,
    pub yt_dlp_available: bool,
    pub ffmpeg_available: bool,
    pub ffprobe_available: bool,
    pub yt_dlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub embedded_login: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpUpdateStatus {
    pub current_version: Option<String>,
    pub latest_version: Option<String>,
    pub last_checked: Option<u64>,
    pub update_available: bool,
    pub updated: bool,
    pub message: String,
}
