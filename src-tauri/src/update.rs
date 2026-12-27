// 应用内更新：端点白名单、上次可用记忆、自动检查调度与安装命令。
//
// 白名单仅保留实测有效的官方与 gh-proxy.com：直连与系统代理都可用，
// 按「上次可用优先、失败才切换」选择；不再强制 no_proxy 或重写下载通道。

use chrono::{Local, Timelike};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::error::AppError;
use crate::sync::MutexExt;
use crate::AppState;

const OFFICIAL_LATEST: &str =
    "https://github.com/StarAsh042/AppUsageTracker/releases/latest/download/latest.json";
const MIRROR_LATEST: &str = "https://gh-proxy.com/https://github.com/StarAsh042/AppUsageTracker/releases/latest/download/latest-mirror.json";
const GH_PROXY_PREFIX: &str = "https://gh-proxy.com/";
const SCHEDULER_TICK_SECS: u64 = 60;

/// 已验证可用的更新端点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMethod {
    Official,
    GhProxy,
}

impl UpdateMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Official => "official",
            Self::GhProxy => "gh-proxy",
        }
    }
}

/// 按上次可用方式排序：上次可用优先，失败才切换另一个。
pub fn select_methods(last_working: &str) -> [UpdateMethod; 2] {
    if last_working == UpdateMethod::GhProxy.as_str() {
        [UpdateMethod::GhProxy, UpdateMethod::Official]
    } else {
        [UpdateMethod::Official, UpdateMethod::GhProxy]
    }
}

/// 清单端点（官方 latest.json / 镜像 latest-mirror.json）。
pub fn manifest_url(method: UpdateMethod) -> url::Url {
    let raw = match method {
        UpdateMethod::Official => OFFICIAL_LATEST,
        UpdateMethod::GhProxy => MIRROR_LATEST,
    };
    url::Url::parse(raw).expect("valid whitelisted manifest url")
}

/// 将安装包 URL 映射到所选端点，仅允许 https 且防止重复加镜像前缀。
pub fn rewrite_asset_url(original: &url::Url, method: UpdateMethod) -> Result<url::Url, AppError> {
    let raw = original.as_str();
    if !matches!(original.scheme(), "https") {
        return Err(AppError::new(
            "update-url",
            format!("不支持的下载链接: {raw}"),
        ));
    }
    let stripped = raw
        .strip_prefix(GH_PROXY_PREFIX)
        .or_else(|| raw.strip_prefix("http://gh-proxy.com/"));
    let target = match (method, stripped) {
        (UpdateMethod::Official, Some(s)) => s.to_string(),
        (UpdateMethod::Official, None) => raw.to_string(),
        (UpdateMethod::GhProxy, Some(s)) => format!("{GH_PROXY_PREFIX}{s}"),
        (UpdateMethod::GhProxy, None) => format!("{GH_PROXY_PREFIX}{raw}"),
    };
    url::Url::parse(&target).map_err(|e| AppError::new("update-url", format!("URL 重写失败: {e}")))
}

/// candidate 是否严格高于 current 与 ignored（忽略同版本、降级不提示）。
pub fn should_prompt_update(candidate: &str, current: &str, ignored: &str) -> bool {
    let Ok(v) = semver::Version::parse(candidate.trim().trim_start_matches('v')) else {
        return false;
    };
    let Ok(cur) = semver::Version::parse(current.trim().trim_start_matches('v')) else {
        return false;
    };
    if v <= cur {
        return false;
    }
    if ignored.trim().is_empty() {
        return true;
    }
    match semver::Version::parse(ignored.trim().trim_start_matches('v')) {
        Ok(ig) => v > ig,
        Err(_) => true,
    }
}

#[derive(Serialize, Clone)]
pub struct UpdateInfo {
    version: String,
    notes: String,
    date: String,
}

/// 依次尝试白名单端点，返回首个成功的 Update 与对应端点。
async fn check_with_methods(app: &AppHandle) -> Result<(Update, UpdateMethod), AppError> {
    let last_working = {
        let st = app.state::<AppState>();
        let s = st.settings.lock_or_recover();
        s.update_last_working_method.clone()
    };
    let mut last_err = String::new();
    for method in select_methods(&last_working) {
        let builder = app
            .updater_builder()
            .endpoints(vec![manifest_url(method)])
            .map_err(|e| AppError::new("update-endpoint", format!("端点配置失败: {e}")))?;
        // 系统代理可用；直连环境由 reqwest 自然失败后切换端点。
        let check = builder
            .build()
            .map_err(|e| AppError::new("update-init", format!("初始化更新器失败: {e}")))?
            .check()
            .await;
        match check {
            Ok(Some(update)) => {
                remember_update_attempt(app, None, Some(method));
                return Ok((update, method));
            }
            Ok(None) => {
                remember_update_attempt(app, None, Some(method));
                return Err(AppError::new("update-latest", "当前已是最新版本"));
            }
            Err(e) => {
                log::warn!("更新端点 {} 检查失败: {e}", method.as_str());
                last_err = e.to_string();
            }
        }
    }
    Err(AppError::new(
        "update-check",
        format!("检查更新失败: {last_err}"),
    ))
}

/// 写回端点记忆与自动检查日期，不触发热键/目录等设置副作用。
pub(crate) fn remember_update_attempt(
    app: &AppHandle,
    check_date: Option<&str>,
    method: Option<UpdateMethod>,
) {
    let st = app.state::<AppState>();
    {
        let mut s = st.settings.lock_or_recover();
        if let Some(d) = check_date {
            s.update_last_check_date = d.to_string();
        }
        if let Some(m) = method {
            s.update_last_working_method = m.as_str().to_string();
        }
    }
    crate::settings::save_settings_file(app);
}

/// 忽略某个版本：写入 ignored_update_version，同版本不再弹窗。
// PR3 接入系统通知「忽略」按钮后调用。
#[allow(dead_code)]
pub(crate) fn ignore_version(app: &AppHandle, version: &str) {
    let st = app.state::<AppState>();
    st.settings.lock_or_recover().ignored_update_version = version.to_string();
    crate::settings::save_settings_file(app);
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, AppError> {
    let (update, _) = check_with_methods(&app).await?;
    Ok(Some(UpdateInfo {
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
        date: update.date.map(|d| d.to_string()).unwrap_or_default(),
    }))
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), AppError> {
    let (mut update, method) = check_with_methods(&app).await?;
    update.download_url = rewrite_asset_url(&update.download_url, method)?;
    let version = update.version.clone();
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| AppError::new("update-install", format!("安装更新失败: {e}")))?;
    log::info!("已更新到 {version}，应用即将重启");
    Ok(())
}

/// 自动检查调度（在 setup 中启动，不依赖主窗口与 WebView）。
pub fn start_update_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let mut last_mode = String::new();
        let mut login_checked = false;
        loop {
            let (mode, hour, today, last_date) = {
                let st = app.state::<AppState>();
                let s = st.settings.lock_or_recover();
                (
                    s.update_check_mode.clone(),
                    s.update_daily_hour,
                    Local::now().format("%Y-%m-%d").to_string(),
                    s.update_last_check_date.clone(),
                )
            };
            if mode != last_mode {
                login_checked = false;
                last_mode = mode.clone();
            }
            match mode.as_str() {
                "login" => {
                    if !login_checked {
                        login_checked = true;
                        run_auto_check(&app, &today).await;
                    }
                }
                "daily" => {
                    let hour_now = Local::now().hour();
                    if hour_now >= hour && last_date != today {
                        run_auto_check(&app, &today).await;
                    }
                }
                _ => {}
            }
            tokio::time::sleep(std::time::Duration::from_secs(SCHEDULER_TICK_SECS)).await;
        }
    });
}

async fn run_auto_check(app: &AppHandle, today: &str) {
    remember_update_attempt(app, Some(today), None);
    let result = check_with_methods(app).await;
    let (update, _method) = match result {
        Ok(v) => v,
        Err(AppError {
            code: "update-latest",
            ..
        }) => return,
        Err(e) => {
            log::warn!("自动检查更新失败（静默）: {e}");
            return;
        }
    };
    let current = app.package_info().version.to_string();
    let ignored = {
        let st = app.state::<AppState>();
        let s = st.settings.lock_or_recover();
        s.ignored_update_version.clone()
    };
    if should_prompt_update(&update.version, &current, &ignored) {
        log::info!("发现可用更新 v{}", update.version);
        // PR3 在此接入系统右下角 Toast 与「升级 / 忽略」按钮。
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 上次可用端点优先且失败才切换() {
        assert_eq!(
            select_methods(""),
            [UpdateMethod::Official, UpdateMethod::GhProxy]
        );
        assert_eq!(
            select_methods("gh-proxy"),
            [UpdateMethod::GhProxy, UpdateMethod::Official]
        );
    }

    #[test]
    fn 清单端点与安装包重写不重复加镜像前缀() {
        assert_eq!(
            manifest_url(UpdateMethod::Official).as_str(),
            OFFICIAL_LATEST
        );
        assert_eq!(manifest_url(UpdateMethod::GhProxy).as_str(), MIRROR_LATEST);
        let raw = url::Url::parse(
            "https://github.com/StarAsh042/AppUsageTracker/releases/download/v0.9.0/a.exe",
        )
        .unwrap();
        let mirrored = rewrite_asset_url(&raw, UpdateMethod::GhProxy).unwrap();
        assert_eq!(mirrored.as_str(), format!("{GH_PROXY_PREFIX}{raw}"));
        assert_eq!(
            rewrite_asset_url(&mirrored, UpdateMethod::GhProxy).unwrap(),
            mirrored
        );
        assert_eq!(
            rewrite_asset_url(&mirrored, UpdateMethod::Official).unwrap(),
            raw
        );
    }

    #[test]
    fn 非_https_链接被拒绝() {
        let bad = url::Url::parse("http://example.com/a.exe").unwrap();
        assert!(rewrite_asset_url(&bad, UpdateMethod::GhProxy).is_err());
    }

    #[test]
    fn 忽略版本只压住同版本与旧版本() {
        assert!(should_prompt_update("0.10.0", "0.9.0", ""));
        assert!(!should_prompt_update("0.9.0", "0.9.0", ""));
        assert!(!should_prompt_update("0.10.0", "0.9.0", "0.10.0"));
        assert!(should_prompt_update("0.11.0", "0.9.0", "0.10.0"));
        assert!(!should_prompt_update("banana", "0.9.0", ""));
    }
}
