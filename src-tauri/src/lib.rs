mod binaries;
mod download;
mod models;
mod parser;
mod updater;

use download::TaskRegistry;
use models::{EnvironmentInfo, ParseRequest, ParseResult, VideoInfo};
use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::webview::Cookie;
use tauri::{Emitter, Manager};

struct RuntimePreferences {
    close_to_tray: AtomicBool,
}

#[tauri::command]
fn set_close_to_tray(preferences: tauri::State<'_, RuntimePreferences>, enabled: bool) {
    preferences.close_to_tray.store(enabled, Ordering::SeqCst);
}

#[tauri::command]
async fn open_youtube_login(app: tauri::AppHandle, target_url: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("youtube-login") {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let url = url::Url::parse(target_url.trim())
        .ok()
        .filter(|url| url.scheme() == "https" && parser::validate_youtube_url(url.as_str()).is_ok())
        .and_then(|url| {
            if url.host_str() == Some("youtu.be") {
                url::Url::parse(&parser::canonical_video_url(url.as_str())).ok()
            } else {
                Some(url)
            }
        })
        .unwrap_or_else(|| url::Url::parse("https://www.youtube.com/").expect("valid YouTube URL"));
    let data_directory = app
        .path()
        .app_data_dir()
        .map_err(|_| "无法创建内置登录环境。".to_string())?
        .join("youtube-login-profile");
    let event_app = app.clone();
    let finish_url = "https://www.youtube.com/clipharbor-login-complete";
    let script = format!(
        r#"
      (() => {{
        const host = window.location.hostname;
        if (host !== 'youtube.com' && !host.endsWith('.youtube.com')) return;
        const install = () => {{
          if (document.getElementById('clipharbor-login-done')) return;
          const button = document.createElement('button');
          button.id = 'clipharbor-login-done';
          button.textContent = '✓ 登录完成';
          button.style.cssText = 'position:fixed;left:14px;top:14px;z-index:2147483647;padding:10px 16px;border:0;border-radius:9px;background:#168982;color:white;font:600 14px -apple-system,BlinkMacSystemFont,sans-serif;box-shadow:0 5px 18px rgba(0,0,0,.25);cursor:pointer';
          button.onclick = () => window.location.href = '{finish_url}';
          (document.body || document.documentElement).appendChild(button);
        }};
        document.addEventListener('DOMContentLoaded', install);
        setInterval(install, 1000);
      }})();
    "#
    );
    tauri::WebviewWindowBuilder::new(&app, "youtube-login", tauri::WebviewUrl::External(url))
        .title("登录 YouTube")
        .inner_size(1060.0, 760.0)
        .min_inner_size(700.0, 520.0)
        .data_directory(data_directory)
        .initialization_script(script)
        .on_navigation(move |url| {
            if url.as_str().starts_with(finish_url) {
                let _ = event_app.emit("youtube-login-finish-requested", ());
                false
            } else {
                true
            }
        })
        .build()
        .map_err(|_| "无法打开内置 YouTube 登录窗口。".to_string())?;
    Ok(())
}

#[tauri::command]
async fn finish_youtube_login(app: tauri::AppHandle) -> Result<usize, String> {
    let window = app
        .get_webview_window("youtube-login")
        .ok_or_else(|| "登录窗口尚未打开。".to_string())?;
    #[cfg(windows)]
    let cookies = window
        .cookies_for_url(url::Url::parse("https://www.youtube.com/").expect("valid YouTube URL"));
    #[cfg(not(windows))]
    let cookies = window.cookies();
    let cookies = cookies.map_err(|_| "无法读取内置浏览器的本地 Cookie。".to_string())?;
    let (content, count) = export_youtube_session(&cookies)
        .ok_or_else(|| "尚未读取到完整的 YouTube 登录状态。请等内置窗口回到 YouTube 并显示账号头像后，再点击 ✓ 登录完成。".to_string())?;
    let path = binaries::embedded_cookies_path(&app)
        .ok_or_else(|| "无法确定 Cookie 保存位置。".to_string())?;
    let directory = path
        .parent()
        .ok_or_else(|| "无法确定 Cookie 保存位置。".to_string())?;
    tokio::fs::create_dir_all(directory)
        .await
        .map_err(|_| "无法创建本地登录目录。".to_string())?;
    let directory = directory.to_owned();
    let saved =
        tokio::task::spawn_blocking(move || persist_youtube_session(&directory, &path, &content))
            .await;
    if !matches!(saved, Ok(Ok(()))) {
        return Err("无法在本机保存登录状态。".to_string());
    }
    let _ = window.close();
    Ok(count)
}

fn persist_youtube_session(
    directory: &std::path::Path,
    path: &std::path::Path,
    content: &str,
) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(content.as_bytes())?;
    file.persist(path)?;
    Ok(())
}

fn export_youtube_session(cookies: &[Cookie<'_>]) -> Option<(String, usize)> {
    let now = std::time::SystemTime::now();
    let mut content = "# Netscape HTTP Cookie File\n# ClipHarbor local YouTube session; do not share this file.\n".to_string();
    let mut count = 0;
    for cookie in cookies {
        // Cookie::domain() removes the leading dot used by Netscape cookie files.
        let (netscape_domain, include_subdomains) = match cookie.domain() {
            Some("youtube.com") => (".youtube.com", "TRUE"),
            Some("www.youtube.com") => ("www.youtube.com", "FALSE"),
            _ => continue,
        };
        let expiration = cookie.expires_datetime();
        if expiration.is_some_and(|date| std::time::SystemTime::from(date) <= now) {
            continue;
        }
        let path = cookie.path().unwrap_or("/");
        let domain = if cookie.http_only().unwrap_or(false) {
            format!("#HttpOnly_{netscape_domain}")
        } else {
            netscape_domain.to_string()
        };
        let secure = if cookie.secure().unwrap_or(false) {
            "TRUE"
        } else {
            "FALSE"
        };
        let expires = expiration.map_or(0, |date| date.unix_timestamp());
        content.push_str(&format!(
            "{domain}\t{include_subdomains}\t{path}\t{secure}\t{expires}\t{}\t{}\n",
            cookie.name(),
            cookie.value()
        ));
        count += 1;
    }
    binaries::valid_youtube_session(&content).then_some((content, count))
}

#[cfg(test)]
mod youtube_session_tests {
    use super::{export_youtube_session, persist_youtube_session, Cookie};

    #[test]
    fn rejects_a_saved_file_with_an_expired_or_unrelated_login_cookie() {
        let login = "www.youtube.com\tFALSE\t/\tTRUE\t0\tLOGIN_INFO\ttest\n";
        for auth in [
            ".google.com\tTRUE\t/\tTRUE\t0\tSAPISID\ttest\n",
            ".youtube.com\tTRUE\t/\tTRUE\t1\tSAPISID\ttest\n",
        ] {
            assert!(!super::binaries::valid_youtube_session(&format!(
                "{login}{auth}"
            )));
        }
    }

    #[test]
    fn requires_current_youtube_authentication_cookies() {
        let cookies = [
            Cookie::parse("LOGIN_INFO=test; Domain=.youtube.com; Path=/").unwrap(),
            Cookie::parse("SAPISID=test; Domain=.google.com; Path=/").unwrap(),
            Cookie::parse(
                "SAPISID=test; Domain=.youtube.com; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            )
            .unwrap(),
            Cookie::parse("__Secure-3PAPISID=test; Domain=www.youtube.com; Path=/watch").unwrap(),
        ];
        assert!(export_youtube_session(&cookies).is_none());
    }

    #[test]
    fn exports_youtube_session_as_netscape_cookies() {
        let cookies = [
            Cookie::parse("LOGIN_INFO=test; Domain=.youtube.com; Path=/; Secure; HttpOnly")
                .unwrap(),
            Cookie::parse("__Secure-3PAPISID=test; Domain=www.youtube.com; Path=/; Secure")
                .unwrap(),
            Cookie::parse("SID=test; Domain=.google.com; Path=/").unwrap(),
        ];
        let (exported, count) = export_youtube_session(&cookies).unwrap();
        assert_eq!(count, 2);
        assert!(exported.contains("#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\ttest\n"));
        assert!(exported.contains("www.youtube.com\tFALSE\t/\tTRUE\t0\t__Secure-3PAPISID\ttest\n"));

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("youtube-cookies.txt");
        std::fs::write(&path, "old session").unwrap();
        persist_youtube_session(directory.path(), &path, &exported).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), exported);
    }
}

#[tauri::command]
fn update_tray_progress(app: tauri::AppHandle, percent: Option<u32>, running: bool) {
    if let Some(tray) = app.tray_by_id("clipharbor-tray") {
        let title = if running {
            percent
                .map(|value| format!("{value}%"))
                .unwrap_or_else(|| "…".to_string())
        } else {
            String::new()
        };
        let _ = tray.set_title((!title.is_empty()).then_some(title));
        let _ = tray.set_tooltip(Some(if running {
            format!(
                "ClipHarbor 正在下载 {}",
                percent.map(|v| format!("{v}%")).unwrap_or_default()
            )
        } else {
            "ClipHarbor".to_string()
        }));
    }
}

#[tauri::command]
async fn get_environment(app: tauri::AppHandle) -> Result<EnvironmentInfo, String> {
    tokio::task::spawn_blocking(move || binaries::environment_info(&app))
        .await
        .map_err(|_| "无法读取本机运行环境。".to_string())
}

#[tauri::command]
async fn check_ytdlp_update(
    app: tauri::AppHandle,
    force: bool,
) -> Result<models::YtDlpUpdateStatus, String> {
    updater::check_and_update(&app, force).await
}

#[tauri::command]
async fn parse_video(
    app: tauri::AppHandle,
    registry: tauri::State<'_, TaskRegistry>,
    request: ParseRequest,
) -> Result<VideoInfo, String> {
    parser::parse_video(&app, Some(registry.inner()), request).await
}

#[tauri::command]
async fn parse_media(app: tauri::AppHandle, request: ParseRequest) -> Result<ParseResult, String> {
    parser::parse_media(&app, request).await
}

#[tauri::command]
async fn start_download(
    app: tauri::AppHandle,
    registry: tauri::State<'_, TaskRegistry>,
    request: models::DownloadRequest,
) -> Result<(), String> {
    download::start_download(app, registry.inner().clone(), request).await
}

#[tauri::command]
async fn cancel_download(
    registry: tauri::State<'_, TaskRegistry>,
    task_id: String,
) -> Result<(), String> {
    registry.cancel(&task_id).await
}

#[tauri::command]
async fn prepare_playlist_directory(
    base_directory: String,
    title: String,
) -> Result<String, String> {
    let base = std::path::PathBuf::from(base_directory);
    if !base.is_dir() {
        return Err("所选保存文件夹不存在，请重新选择。".to_string());
    }
    let directory = base.join(download::sanitize_filename(&title));
    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(|_| "无法创建播放列表文件夹，请检查写入权限。".to_string())?;
    Ok(directory.to_string_lossy().to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(TaskRegistry::default())
        .manage(RuntimePreferences {
            close_to_tray: AtomicBool::new(true),
        })
        .setup(|app| {
            let icon = app.default_window_icon().cloned();
            let show_item =
                tauri::menu::MenuItem::with_id(app, "tray-show", "显示主界面", true, None::<&str>)?;
            let cancel_all_item = tauri::menu::MenuItem::with_id(
                app,
                "tray-cancel-all",
                "取消全部任务",
                true,
                None::<&str>,
            )?;
            let separator = tauri::menu::PredefinedMenuItem::separator(app)?;
            let quit_item = tauri::menu::MenuItem::with_id(
                app,
                "tray-quit",
                "退出",
                true,
                Some("CmdOrCtrl+Q"),
            )?;
            let tray_menu = tauri::menu::Menu::with_items(
                app,
                &[&show_item, &cancel_all_item, &separator, &quit_item],
            )?;
            let mut tray = tauri::tray::TrayIconBuilder::with_id("clipharbor-tray")
                .tooltip("ClipHarbor")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray-show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "tray-cancel-all" => {
                        let _ = app.emit("tray-cancel-all-requested", ());
                    }
                    "tray-quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                });
            if let Some(icon) = icon {
                tray = tray.icon(icon);
            }
            tray.build(app)?;
            let _ = app.get_webview_window("main").map(|window| window.show());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if window
                        .app_handle()
                        .state::<RuntimePreferences>()
                        .close_to_tray
                        .load(Ordering::SeqCst)
                    {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_environment,
            check_ytdlp_update,
            parse_video,
            parse_media,
            start_download,
            cancel_download,
            prepare_playlist_directory,
            update_tray_progress,
            open_youtube_login,
            finish_youtube_login,
            set_close_to_tray
        ])
        .run(tauri::generate_context!())
        .expect("failed to run ClipHarbor");
}
