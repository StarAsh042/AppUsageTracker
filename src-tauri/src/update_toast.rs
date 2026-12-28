// 系统右下角原生 Toast：发现更新（升级 / 忽略）、下载进度条与下载完成（自动安装）。
// 不依赖主窗口或 WebView，开机自启（--autostart）时同样可见。

#[cfg(not(windows))]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::AppHandle;

use crate::update::DownloadProgress;

#[cfg(windows)]
const PROGRESS_TOAST_INTERVAL_MS: u64 = 1000;
#[cfg(windows)]
static LAST_PROGRESS_TOAST_MS: AtomicU64 = AtomicU64::new(0);
#[cfg(not(windows))]
static LAST_VERSION: Mutex<String> = Mutex::new(String::new());

#[cfg(windows)]
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn human_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn format_progress_text(p: &DownloadProgress) -> String {
    let total = p.total.map(human_mb).unwrap_or_else(|| "未知大小".into());
    format!("{:.0}% · {} / {}", p.percent, human_mb(p.downloaded), total)
}

/// 解析 Toast 按钮动作；与 UI 文案分离，便于单元测试。
pub fn parse_update_action(action: &str) -> Option<(&'static str, &str)> {
    let (verb, rest) = action.split_once(':')?;
    match verb {
        "upgrade" => Some(("upgrade", rest)),
        "ignore" => Some(("ignore", rest)),
        "install" => Some(("install", rest)),
        _ => None,
    }
}

fn handle_update_action(app: &AppHandle, action: &str) {
    let Some((verb, version)) = parse_update_action(action) else {
        return;
    };
    #[cfg(not(windows))]
    let version = if version.is_empty() {
        LAST_VERSION.lock().map(|v| v.clone()).unwrap_or_default()
    } else {
        version.to_string()
    };
    #[cfg(windows)]
    let version = version.to_string();
    match verb {
        "upgrade" => {
            log::info!("用户点击升级，开始下载 v{version}");
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::update::start_update_download(app.clone()).await {
                    log::warn!("启动更新包下载失败: {e}");
                    show_update_error(&app, &e.message);
                }
            });
        }
        "ignore" => {
            log::info!("用户忽略更新 v{version}");
            crate::update::ignore_version(app, &version);
        }
        "install" => {
            log::info!("用户点击自动安装 v{version}");
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::update::install_downloaded_update(app, version).await {
                    log::warn!("安装更新失败: {e}");
                }
            });
        }
        _ => {}
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::update::UpdateStage;
    use tauri_winrt_notification::{Duration, Progress, Toast};

    fn app_id(app: &AppHandle) -> String {
        // 与 tauri-plugin-notification 一致：仅安装版设置 AppUserModelID，
        // 从 target/debug 或 target/release 运行时回退到 PowerShell 的 ID。
        let exe = match tauri::utils::platform::current_exe() {
            Ok(p) => p,
            Err(_) => return Toast::POWERSHELL_APP_ID.to_string(),
        };
        let dir = exe
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if dir.ends_with(&format!(
            "{}target{}debug",
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        )) || dir.ends_with(&format!(
            "{}target{}release",
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        )) {
            Toast::POWERSHELL_APP_ID.to_string()
        } else {
            app.config().identifier.clone()
        }
    }

    fn spawn_show(
        build: impl FnOnce(String) -> Toast + Send + 'static,
        app: &AppHandle,
        keep_alive_secs: u64,
    ) {
        let id = app_id(app);
        std::thread::Builder::new()
            .name("update-toast".into())
            .spawn(move || {
                let toast = build(id);
                match toast.show() {
                    Ok(()) if keep_alive_secs > 0 => {
                        // 保持 WinRT 激活回调存活至 Toast 过期，否则按钮点击可能丢失。
                        std::thread::sleep(std::time::Duration::from_secs(keep_alive_secs));
                    }
                    Ok(()) => {}
                    Err(e) => log::warn!("系统更新通知显示失败: {e}"),
                }
            })
            .ok();
    }

    pub fn init_update_toasts(_app: &AppHandle) {}

    pub fn show_update_available(app: &AppHandle, version: &str) {
        let app_clone = app.clone();
        let version = version.to_string();
        spawn_show(
            move |id| {
                let upgrade = format!("upgrade:{version}");
                let ignore = format!("ignore:{version}");
                let on_tap = upgrade.clone();
                let click_app = app_clone.clone();
                Toast::new(&id)
                    .title("发现新版本")
                    .text1(&format!("AppUsageTracker v{version} 可更新"))
                    .text2("点击「升级」直接下载，无需打开主界面")
                    .duration(Duration::Long)
                    .sound(None)
                    .add_button("升级", &upgrade)
                    .add_button("忽略", &ignore)
                    .on_activated(move |action| {
                        handle_update_action(&click_app, action.as_deref().unwrap_or(&on_tap));
                        Ok(())
                    })
            },
            app,
            30,
        );
    }

    pub fn show_update_progress(app: &AppHandle, p: &DownloadProgress) {
        if p.stage != UpdateStage::Downloading {
            return;
        }
        let now = now_ms();
        if now.saturating_sub(LAST_PROGRESS_TOAST_MS.load(Ordering::Acquire))
            < PROGRESS_TOAST_INTERVAL_MS
        {
            return;
        }
        LAST_PROGRESS_TOAST_MS.store(now, Ordering::Release);
        let version = p.version.clone();
        let text = format_progress_text(p);
        let value = (p.percent / 100.0).clamp(0.0, 1.0);
        let value_string = format!("{:.0}%", p.percent);
        spawn_show(
            move |id| {
                let progress = Progress {
                    tag: format!("appusage-update-progress-{version}"),
                    title: format!("v{version}"),
                    status: "正在下载更新包…".into(),
                    value,
                    value_string,
                };
                Toast::new(&id)
                    .title("正在下载更新")
                    .text1(&text)
                    .duration(Duration::Long)
                    .sound(None)
                    .progress(&progress)
            },
            app,
            0,
        );
    }

    pub fn show_update_ready(app: &AppHandle, version: &str) {
        let app_clone = app.clone();
        let version = version.to_string();
        spawn_show(
            move |id| {
                let action = format!("install:{version}");
                let on_tap = action.clone();
                let click_app = app_clone.clone();
                Toast::new(&id)
                    .title("更新下载完成")
                    .text1(&format!("v{version} 已校验通过"))
                    .text2("点击「自动安装」完成升级并重启应用")
                    .duration(Duration::Long)
                    .sound(None)
                    .add_button("自动安装", &action)
                    .on_activated(move |clicked| {
                        handle_update_action(&click_app, clicked.as_deref().unwrap_or(&on_tap));
                        Ok(())
                    })
            },
            app,
            30,
        );
    }

    pub fn show_update_error(app: &AppHandle, message: &str) {
        let message = message.to_string();
        spawn_show(
            move |id| {
                Toast::new(&id)
                    .title("更新下载失败")
                    .text1(&message)
                    .duration(Duration::Short)
                    .sound(None)
            },
            app,
            0,
        );
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    use tauri_plugin_notification::{Action, ActionType, NotificationExt};

    pub fn init_update_toasts(app: &AppHandle) {
        let install = ActionType::builder("update-actions")
            .actions(vec![
                Action::builder("upgrade", "升级").build(),
                Action::builder("ignore", "忽略").build(),
                Action::builder("install", "自动安装").build(),
            ])
            .build();
        let _ = app.notification().register_action_types(vec![install]);
        let click_app = app.clone();
        let _ = app.notification().on_action(move |performed| {
            handle_update_action(&click_app, performed.action_id());
        });
    }

    pub fn show_update_available(app: &AppHandle, version: &str) {
        remember_version(version);
        let _ = app
            .notification()
            .builder()
            .title("发现新版本")
            .body(format!(
                "AppUsageTracker v{version} 可更新，点击升级直接下载"
            ))
            .action_type_id("update-actions")
            .show();
    }

    pub fn show_update_progress(_app: &AppHandle, _p: &DownloadProgress) {}

    pub fn show_update_ready(app: &AppHandle, version: &str) {
        remember_version(version);
        let _ = app
            .notification()
            .builder()
            .title("更新下载完成")
            .body(format!("v{version} 已校验通过，点击自动安装"))
            .action_type_id("update-actions")
            .show();
    }

    pub fn show_update_error(_app: &AppHandle, _message: &str) {}
}

pub use platform::{
    init_update_toasts, show_update_available, show_update_error, show_update_progress,
    show_update_ready,
};

#[cfg(not(windows))]
fn remember_version(version: &str) {
    if let Ok(mut v) = LAST_VERSION.lock() {
        *v = version.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::UpdateStage;

    #[test]
    fn 按钮动作只接受白名单且保留版本号() {
        assert_eq!(
            parse_update_action("upgrade:0.10.0"),
            Some(("upgrade", "0.10.0"))
        );
        assert_eq!(
            parse_update_action("ignore:0.10.0"),
            Some(("ignore", "0.10.0"))
        );
        assert_eq!(
            parse_update_action("install:0.10.0"),
            Some(("install", "0.10.0"))
        );
        assert_eq!(parse_update_action("other:0.10.0"), None);
        assert_eq!(parse_update_action("upgrade"), None);
    }

    #[test]
    fn 进度文案包含百分比与下载量() {
        let p = DownloadProgress::new(
            UpdateStage::Downloading,
            "0.10.0",
            1024 * 1024,
            Some(4 * 1024 * 1024),
            None,
        );
        assert_eq!(format_progress_text(&p), "25% · 1.0 MB / 4.0 MB");
    }
}
