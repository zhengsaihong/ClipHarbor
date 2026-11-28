use crate::{binaries, models::YtDlpUpdateStatus};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::Manager;
use tokio::{
    fs,
    process::Command,
    time::{timeout, Duration},
};

const CHECK_INTERVAL_SECONDS: u64 = 7 * 24 * 60 * 60;
const RELEASE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LatestRelease {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateMetadata {
    last_checked: Option<u64>,
    latest_version: Option<String>,
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn version_normalized(value: &str) -> &str {
    value.trim().trim_start_matches('v')
}

fn use_python_script() -> bool {
    !cfg!(target_os = "windows") && binaries::python_path().is_some()
}

fn asset_name(script: bool) -> &'static str {
    if script {
        "yt-dlp"
    } else if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else {
        "yt-dlp_linux"
    }
}

fn cached_filename(script: bool) -> &'static str {
    if script {
        "yt-dlp.py"
    } else if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

fn data_paths(app: &tauri::AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|_| "无法确定应用数据目录。".to_string())?;
    Ok((
        root.join("tools")
            .join(cached_filename(use_python_script())),
        root.join("yt-dlp-update.json"),
    ))
}

async fn read_metadata(path: &Path) -> UpdateMetadata {
    fs::read(path)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

async fn save_metadata(path: &Path, metadata: &UpdateMetadata) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|_| "无法创建应用数据目录。".to_string())?;
    }
    let bytes =
        serde_json::to_vec_pretty(metadata).map_err(|_| "无法保存更新状态。".to_string())?;
    fs::write(path, bytes)
        .await
        .map_err(|_| "无法保存更新状态。".to_string())
}

async fn executable_version(path: &Path, script: bool) -> Option<String> {
    let command = if script {
        binaries::background_command(binaries::python_path()?)
    } else {
        binaries::background_command(path)
    };
    let mut command = Command::from(command);
    if script {
        command.arg(path);
    }
    let result = timeout(Duration::from_secs(8), command.arg("--version").output())
        .await
        .ok()?
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_string())
}

async fn expected_digest(
    client: &reqwest::Client,
    release: &LatestRelease,
    asset: &ReleaseAsset,
) -> Result<String, String> {
    if let Some(value) = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
    {
        return Ok(value.to_ascii_lowercase());
    }
    let sums = release
        .assets
        .iter()
        .find(|candidate| candidate.name == "SHA2-256SUMS")
        .ok_or_else(|| "GitHub Release 没有提供 SHA-256 校验信息，已取消更新。".to_string())?;
    let text = client
        .get(&sums.browser_download_url)
        .send()
        .await
        .map_err(|_| "无法下载 yt-dlp 校验文件。".to_string())?
        .error_for_status()
        .map_err(|_| "yt-dlp 校验文件下载失败。".to_string())?
        .text()
        .await
        .map_err(|_| "无法读取 yt-dlp 校验文件。".to_string())?;
    text.lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let digest = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            (name == asset.name).then(|| digest.to_ascii_lowercase())
        })
        .ok_or_else(|| "校验文件中没有当前平台的 yt-dlp 记录。".to_string())
}

#[cfg(unix)]
async fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)
        .await
        .map_err(|_| "无法读取新版本权限。".to_string())?
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
        .await
        .map_err(|_| "无法设置新版本执行权限。".to_string())
}

#[cfg(not(unix))]
async fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

async fn install_atomically(
    destination: &Path,
    bytes: &[u8],
    expected_sha256: &str,
    latest: &str,
    script: bool,
) -> Result<(), String> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if actual != expected_sha256 {
        return Err("yt-dlp 下载文件的 SHA-256 校验失败，旧版本保持不变。".to_string());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| "更新目录无效。".to_string())?;
    fs::create_dir_all(parent)
        .await
        .map_err(|_| "无法创建本地工具目录。".to_string())?;
    let temporary = parent.join(if cfg!(windows) {
        "yt-dlp.next.exe"
    } else {
        "yt-dlp.next"
    });
    let backup = parent.join(if cfg!(windows) {
        "yt-dlp.previous.exe"
    } else {
        "yt-dlp.previous"
    });
    fs::write(&temporary, bytes)
        .await
        .map_err(|_| "无法写入 yt-dlp 新版本。".to_string())?;
    make_executable(&temporary).await?;
    let verified = executable_version(&temporary, script)
        .await
        .ok_or_else(|| "下载的 yt-dlp 无法运行，旧版本保持不变。".to_string())?;
    if version_normalized(&verified) != version_normalized(latest) {
        let _ = fs::remove_file(&temporary).await;
        return Err("yt-dlp 下载版本与 GitHub Release 不一致。".to_string());
    }
    let _ = fs::remove_file(&backup).await;
    if destination.exists() {
        fs::rename(destination, &backup)
            .await
            .map_err(|_| "无法备份当前 yt-dlp。".to_string())?;
    }
    if let Err(error) = fs::rename(&temporary, destination).await {
        if backup.exists() {
            let _ = fs::rename(&backup, destination).await;
        }
        return Err(format!("无法启用新 yt-dlp：{error}"));
    }
    Ok(())
}

pub async fn check_and_update(
    app: &tauri::AppHandle,
    force: bool,
) -> Result<YtDlpUpdateStatus, String> {
    let (destination, metadata_path) = data_paths(app)?;
    let script = use_python_script();
    let mut metadata = read_metadata(&metadata_path).await;
    let current_path = if script {
        binaries::resolve_ytdlp_script(app)
    } else {
        binaries::resolve_binary(app, "yt-dlp")
    };
    let mut current_version = match current_path.as_deref() {
        Some(path) => executable_version(path, script).await,
        None => None,
    };
    let now = now_epoch();
    let has_current_release = metadata
        .latest_version
        .as_deref()
        .zip(current_version.as_deref())
        .is_some_and(|(latest, current)| version_normalized(latest) == version_normalized(current));
    if !force
        && has_current_release
        && metadata
            .last_checked
            .is_some_and(|checked| now.saturating_sub(checked) < CHECK_INTERVAL_SECONDS)
    {
        return Ok(YtDlpUpdateStatus {
            current_version,
            latest_version: metadata.latest_version,
            last_checked: metadata.last_checked,
            update_available: false,
            updated: false,
            message: "使用本地 yt-dlp；距离上次检查不足 7 天。".to_string(),
        });
    }

    let client = reqwest::Client::builder()
        .user_agent("ClipHarbor/0.1 (+https://github.com/yt-dlp/yt-dlp)")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|_| "无法创建 GitHub 更新请求。".to_string())?;
    let release: LatestRelease = client
        .get(RELEASE_API)
        .send()
        .await
        .map_err(|_| "无法连接 GitHub；继续使用本地 yt-dlp。".to_string())?
        .error_for_status()
        .map_err(|_| "GitHub Release 检查失败；继续使用本地 yt-dlp。".to_string())?
        .json()
        .await
        .map_err(|_| "无法读取 GitHub Release 信息。".to_string())?;
    metadata.last_checked = Some(now);
    metadata.latest_version = Some(release.tag_name.clone());

    if current_version
        .as_deref()
        .is_some_and(|current| version_normalized(current) == version_normalized(&release.tag_name))
    {
        save_metadata(&metadata_path, &metadata).await?;
        return Ok(YtDlpUpdateStatus {
            current_version,
            latest_version: Some(release.tag_name),
            last_checked: Some(now),
            update_available: false,
            updated: false,
            message: "yt-dlp 已是 GitHub 最新版本。".to_string(),
        });
    }

    let asset = release
        .assets
        .iter()
        .find(|candidate| candidate.name == asset_name(script))
        .ok_or_else(|| "GitHub Release 没有当前系统的 yt-dlp 文件。".to_string())?;
    let digest = expected_digest(&client, &release, asset).await?;
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|_| "无法下载 yt-dlp 新版本；继续使用旧版本。".to_string())?
        .error_for_status()
        .map_err(|_| "yt-dlp 新版本下载失败；继续使用旧版本。".to_string())?
        .bytes()
        .await
        .map_err(|_| "无法读取 yt-dlp 新版本。".to_string())?;
    install_atomically(&destination, &bytes, &digest, &release.tag_name, script).await?;
    save_metadata(&metadata_path, &metadata).await?;
    current_version = executable_version(&destination, script).await;
    Ok(YtDlpUpdateStatus {
        current_version,
        latest_version: Some(release.tag_name),
        last_checked: Some(now),
        update_available: false,
        updated: true,
        message: "yt-dlp 已从 GitHub 更新并保存在本地。".to_string(),
    })
}
