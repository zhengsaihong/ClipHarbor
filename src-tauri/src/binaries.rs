use crate::models::EnvironmentInfo;
use std::{
    env,
    ffi::OsStr,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::Manager;

pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn path_candidate(name: &str) -> Option<PathBuf> {
    let executable = executable_name(name);
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|directory| directory.join(&executable))
            .find(|path| is_executable_file(path))
    })
}

pub fn python_path() -> Option<PathBuf> {
    if let Some(value) = env::var_os("CLIPHARBOR_PYTHON") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let homebrew = PathBuf::from("/opt/homebrew/bin/python3");
        if homebrew.is_file() {
            return Some(homebrew);
        }
    }
    path_candidate("python3")
}

pub fn resolve_ytdlp_script(app: &tauri::AppHandle) -> Option<PathBuf> {
    if cfg!(windows) || python_path().is_none() {
        return None;
    }
    let mut candidates = Vec::new();
    if let Ok(app_data) = app.path().app_data_dir() {
        candidates.push(app_data.join("tools/yt-dlp.py"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join("yt-dlp.py"));
        candidates.push(resources.join("binaries/yt-dlp.py"));
    }
    if let Ok(current_dir) = env::current_dir() {
        candidates.push(current_dir.join("src-tauri/binaries/yt-dlp.py"));
        candidates.push(current_dir.join("binaries/yt-dlp.py"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub fn yt_dlp_command(app: &tauri::AppHandle) -> Result<tokio::process::Command, String> {
    if let (Some(python), Some(script)) = (python_path(), resolve_ytdlp_script(app)) {
        let mut command = background_command(python);
        command.arg(script);
        return Ok(command.into());
    }
    let executable = resolve_binary(app, "yt-dlp")
        .ok_or_else(|| "尚未找到本地 yt-dlp。请先运行依赖安装脚本。".to_string())?;
    Ok(background_command(executable).into())
}

fn find_prefixed(directory: &Path, name: &str) -> Option<PathBuf> {
    let expected = executable_name(name);
    if is_executable_file(&directory.join(&expected)) {
        return Some(directory.join(expected));
    }
    fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .find_map(|entry| {
            let file_name = entry.file_name().to_string_lossy().to_string();
            let valid = if cfg!(windows) {
                file_name.starts_with(&format!("{name}-")) && file_name.ends_with(".exe")
            } else {
                file_name.starts_with(&format!("{name}-"))
            };
            valid
                .then_some(entry.path())
                .filter(|path| is_executable_file(path))
        })
}

pub fn resolve_binary(app: &tauri::AppHandle, name: &str) -> Option<PathBuf> {
    let environment_key = match name {
        "yt-dlp" => "CLIPHARBOR_YTDLP",
        "ffmpeg" => "CLIPHARBOR_FFMPEG",
        "ffprobe" => "CLIPHARBOR_FFPROBE",
        "deno" => "CLIPHARBOR_DENO",
        _ => "",
    };

    if !environment_key.is_empty() {
        if let Some(value) = env::var_os(environment_key) {
            let path = PathBuf::from(value);
            if is_executable_file(&path) {
                return Some(path);
            }
        }
    }

    if name == "yt-dlp" {
        if let Ok(app_data_dir) = app.path().app_data_dir() {
            let cached = app_data_dir.join("tools").join(executable_name(name));
            if is_executable_file(&cached) {
                return Some(cached);
            }
        }
    }

    if let Ok(resource_dir) = app.path().resource_dir() {
        #[cfg(windows)]
        {
            let path = resource_dir.join("bin").join(executable_name(name));
            if is_executable_file(&path) {
                return Some(path);
            }
        }
        #[cfg(not(windows))]
        for directory in [resource_dir.clone(), resource_dir.join("binaries")] {
            if let Some(path) = find_prefixed(&directory, name) {
                return Some(path);
            }
        }
    }

    #[cfg(not(windows))]
    if let Ok(current_executable) = env::current_exe() {
        if let Some(executable_directory) = current_executable.parent() {
            if let Some(path) = find_prefixed(executable_directory, name) {
                return Some(path);
            }
        }
    }

    if let Ok(current_dir) = env::current_dir() {
        for directory in [
            current_dir.join("src-tauri/binaries"),
            current_dir.join("binaries"),
        ] {
            if let Some(path) = find_prefixed(&directory, name) {
                return Some(path);
            }
        }
    }

    path_candidate(name)
}

pub fn binary_version(path: Option<&Path>, arguments: &[&str]) -> Option<String> {
    let path = path?;
    let output = background_command(path).args(arguments).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().next().map(|line| {
        let trimmed = line.trim();
        if trimmed.len() > 48 {
            format!("{}…", &trimmed[..48])
        } else {
            trimmed.to_string()
        }
    })
}

fn ytdlp_version(app: &tauri::AppHandle) -> Option<String> {
    if let (Some(python), Some(script)) = (python_path(), resolve_ytdlp_script(app)) {
        return binary_version(Some(&python), &[script.to_str()?, "--version"]);
    }
    let executable = resolve_binary(app, "yt-dlp");
    binary_version(executable.as_deref(), &["--version"])
}

fn installed_browsers() -> Vec<String> {
    let mut browsers = Vec::new();
    let home = dirs::home_dir().unwrap_or_default();

    #[cfg(target_os = "macos")]
    {
        let candidates = [
            ("Chrome", PathBuf::from("/Applications/Google Chrome.app")),
            ("Edge", PathBuf::from("/Applications/Microsoft Edge.app")),
            ("Firefox", PathBuf::from("/Applications/Firefox.app")),
            ("Safari", PathBuf::from("/Applications/Safari.app")),
        ];
        for (name, path) in candidates {
            if path.exists() {
                browsers.push(name.to_string());
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let local = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        let roaming = env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        let candidates = [
            ("Chrome", local.join("Google/Chrome/User Data")),
            ("Edge", local.join("Microsoft/Edge/User Data")),
            ("Firefox", roaming.join("Mozilla/Firefox/Profiles")),
        ];
        for (name, path) in candidates {
            if path.exists() {
                browsers.push(name.to_string());
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let candidates = [
            ("Chrome", home.join(".config/google-chrome")),
            ("Edge", home.join(".config/microsoft-edge")),
            ("Firefox", home.join(".mozilla/firefox")),
        ];
        for (name, path) in candidates {
            if path.exists() {
                browsers.push(name.to_string());
            }
        }
    }

    let _ = home;
    browsers
}

pub fn browser_argument(browser: &str) -> Result<&'static str, String> {
    match browser.to_ascii_lowercase().as_str() {
        "chrome" => Ok("chrome"),
        "edge" => Ok("edge"),
        "firefox" => Ok("firefox"),
        "safari" => Ok("safari"),
        _ => Err("不支持所选浏览器，请在设置中重新选择。".to_string()),
    }
}

pub fn embedded_cookies_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("auth/youtube-cookies.txt"))
}

pub(crate) fn valid_youtube_session(content: &str) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut login_info = false;
    let mut auth_cookie = false;
    for line in content.lines() {
        let fields = line
            .trim_start_matches("#HttpOnly_")
            .split('\t')
            .collect::<Vec<_>>();
        let [domain, _, "/", _, expiration, name, value] = fields.as_slice() else {
            continue;
        };
        if !matches!(*domain, ".youtube.com" | "youtube.com" | "www.youtube.com")
            || value.is_empty()
            || !expiration
                .parse::<u64>()
                .is_ok_and(|seconds| seconds == 0 || seconds > now)
        {
            continue;
        }
        login_info |= *name == "LOGIN_INFO";
        auth_cookie |= matches!(*name, "SAPISID" | "__Secure-1PAPISID" | "__Secure-3PAPISID");
    }
    login_info && auth_cookie
}

fn embedded_session(app: &tauri::AppHandle) -> Option<String> {
    let content = fs::read_to_string(embedded_cookies_path(app)?).ok()?;
    valid_youtube_session(&content).then_some(content)
}

pub(crate) fn has_embedded_session(app: &tauri::AppHandle) -> bool {
    embedded_session(app).is_some()
}

pub fn add_authentication(
    app: &tauri::AppHandle,
    command: &mut tokio::process::Command,
    browser: Option<&str>,
) -> Result<Option<tempfile::TempPath>, String> {
    add_authentication_with(app, command, browser, true)
}

/// `use_browser` is false when an earlier attempt already proved the chosen
/// browser's cookie database cannot be read, so the command runs publicly.
pub fn add_authentication_with(
    app: &tauri::AppHandle,
    command: &mut tokio::process::Command,
    browser: Option<&str>,
    use_browser: bool,
) -> Result<Option<tempfile::TempPath>, String> {
    if let Some(content) = embedded_session(app) {
        // A session saved by the built-in login window is the one the user just
        // confirmed, so it wins over a browser whose cookie database may be locked.
        let mut cookies = tempfile::NamedTempFile::new()
            .map_err(|_| "无法创建临时 YouTube 会话文件。".to_string())?;
        cookies
            .write_all(content.as_bytes())
            .map_err(|_| "无法复制本地 YouTube 登录状态。".to_string())?;
        let cookies = cookies.into_temp_path();
        command.arg("--cookies").arg(&cookies);
        return Ok(Some(cookies));
    }
    if let Some(browser) = browser.filter(|_| use_browser) {
        command
            .arg("--cookies-from-browser")
            .arg(browser_argument(browser)?);
    }
    Ok(None)
}

pub fn add_javascript_runtime(app: &tauri::AppHandle, command: &mut tokio::process::Command) {
    if let Some(deno) = resolve_binary(app, "deno") {
        command
            .arg("--no-js-runtimes")
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.to_string_lossy()))
            .arg("--remote-components")
            .arg("ejs:github");
    }
}

pub fn environment_info(app: &tauri::AppHandle) -> EnvironmentInfo {
    let yt_dlp = resolve_binary(app, "yt-dlp");
    let ffmpeg = resolve_binary(app, "ffmpeg");
    let ffprobe = resolve_binary(app, "ffprobe");
    EnvironmentInfo {
        output_directory: dirs::download_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
            .to_string_lossy()
            .to_string(),
        browsers: installed_browsers(),
        yt_dlp_available: yt_dlp.is_some(),
        ffmpeg_available: ffmpeg.is_some(),
        ffprobe_available: ffprobe.is_some(),
        yt_dlp_version: ytdlp_version(app),
        ffmpeg_version: binary_version(ffmpeg.as_deref(), &["-version"]),
        embedded_login: has_embedded_session(app),
    }
}
