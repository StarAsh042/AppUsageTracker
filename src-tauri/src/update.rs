// 应用内更新：端点白名单、上次可用记忆、自动检查调度与安装命令。
//
// 白名单仅保留实测有效的官方与 gh-proxy.com：直连与系统代理都可用，
// 按「上次可用优先、失败才切换」选择；不再强制 no_proxy 或重写下载通道。

use chrono::{Local, Timelike};
use rust_i18n::t;
use serde::Serialize;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::AppState;
use crate::error::AppError;
use crate::sync::MutexExt;

const OFFICIAL_LATEST: &str =
    "https://github.com/StarAsh042/AppUsageTracker/releases/latest/download/latest.json";
const MIRROR_LATEST: &str = "https://gh-proxy.com/https://github.com/StarAsh042/AppUsageTracker/releases/latest/download/latest-mirror.json";
const GH_PROXY_PREFIX: &str = "https://gh-proxy.com/";
const SCHEDULER_TICK_SECS: u64 = 60;
const MAX_DOWNLOAD_ATTEMPTS: u8 = 4;
const PROGRESS_STEP_BYTES: u64 = 256 * 1024;
const RETRY_BACKOFF_SECS: [u64; 3] = [60, 120, 300];
static UPDATE_DOWNLOADING: AtomicBool = AtomicBool::new(false);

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

/// 解析仅用于本地调试的更新清单覆盖值；只允许回环 http/https 地址。
#[cfg(debug_assertions)]
fn parse_test_manifest_url(raw: &str) -> Result<Option<url::Url>, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let url = url::Url::parse(trimmed)
        .map_err(|e| AppError::new("update-test", t!("测试更新清单地址无效: %{err}", err = e)))?;
    let host_ok = match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !matches!(url.scheme(), "http" | "https") || !host_ok {
        return Err(AppError::new(
            "update-test",
            t!("测试更新清单仅允许回环 http/https 地址"),
        ));
    }
    Ok(Some(url))
}

#[cfg(debug_assertions)]
fn test_manifest_url() -> Result<Option<url::Url>, AppError> {
    match std::env::var("APP_USAGE_UPDATE_TEST_MANIFEST") {
        Ok(raw) => parse_test_manifest_url(&raw),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(e) => Err(AppError::new("update-test", e.to_string())),
    }
}

/// 将安装包 URL 映射到所选端点，仅允许 https 且防止重复加镜像前缀。
pub fn rewrite_asset_url(original: &url::Url, method: UpdateMethod) -> Result<url::Url, AppError> {
    let raw = original.as_str();
    if !matches!(original.scheme(), "https") {
        return Err(AppError::new(
            "update-url",
            t!("不支持的下载链接: %{raw}", raw = raw),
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
    url::Url::parse(&target)
        .map_err(|e| AppError::new("update-url", t!("URL 重写失败: %{err}", err = e)))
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
    #[cfg(debug_assertions)]
    if let Some(endpoint) = test_manifest_url()? {
        log::warn!("更新测试入口启用，仅请求本地清单: {endpoint}");
        let builder = app
            .updater_builder()
            .endpoints(vec![endpoint])
            .map_err(|e| AppError::new("update-test", t!("端点配置失败: %{err}", err = e)))?;
        let check = builder
            .build()
            .map_err(|e| AppError::new("update-test", t!("初始化更新器失败: %{err}", err = e)))?
            .check()
            .await;
        return match check {
            Ok(Some(update)) => Ok((update, UpdateMethod::Official)),
            Ok(None) => Err(AppError::new("update-latest", t!("当前已是最新版本"))),
            Err(e) => {
                log::warn!("更新测试清单检查失败: {e}");
                Err(AppError::new(
                    "update-test",
                    t!("测试更新清单检查失败: %{err}", err = e.to_string()),
                ))
            }
        };
    }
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
            .map_err(|e| AppError::new("update-endpoint", t!("端点配置失败: %{err}", err = e)))?;
        // 系统代理可用；直连环境由 reqwest 自然失败后切换端点。
        let check = builder
            .build()
            .map_err(|e| AppError::new("update-init", t!("初始化更新器失败: %{err}", err = e)))?
            .check()
            .await;
        match check {
            Ok(Some(update)) => {
                remember_update_attempt(app, None, Some(method));
                return Ok((update, method));
            }
            Ok(None) => {
                remember_update_attempt(app, None, Some(method));
                return Err(AppError::new("update-latest", t!("当前已是最新版本")));
            }
            Err(e) => {
                log::warn!("更新端点 {} 检查失败: {e}", method.as_str());
                last_err = e.to_string();
            }
        }
    }
    Err(AppError::new(
        "update-check",
        t!("检查更新失败: %{err}", err = last_err.as_str()),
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
    let _ = crate::settings::save_settings_file(app);
}

/// 忽略某个版本：写入 ignored_update_version，同版本不再弹窗。
pub(crate) fn ignore_version(app: &AppHandle, version: &str) {
    let st = app.state::<AppState>();
    st.settings.lock_or_recover().ignored_update_version = version.to_string();
    let _ = crate::settings::save_settings_file(app);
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

/// 更新下载状态机的阶段；serde 输出与前端 `UpdateStage` 约定一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    Downloading,
    Ready,
    Error,
}

/// 下载进度事件载荷，供原生 Toast 与设置页订阅。
#[derive(Serialize, Clone, Debug)]
pub struct DownloadProgress {
    pub stage: UpdateStage,
    pub version: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: f32,
    pub message: Option<String>,
}

impl DownloadProgress {
    pub fn new(
        stage: UpdateStage,
        version: impl Into<String>,
        downloaded: u64,
        total: Option<u64>,
        message: Option<String>,
    ) -> Self {
        Self {
            stage,
            version: version.into(),
            downloaded,
            total,
            percent: progress_percent(downloaded, total),
            message,
        }
    }
}

pub fn emit_progress(app: &AppHandle, p: &DownloadProgress) {
    let _ = app.emit("update://progress", p);
    crate::update_toast::show_update_progress(app, p);
    match p.stage {
        UpdateStage::Ready => crate::update_toast::show_update_ready(app, &p.version),
        UpdateStage::Error => crate::update_toast::show_update_error(
            app,
            p.message.as_deref().unwrap_or("更新下载失败"),
        ),
        UpdateStage::Downloading => {}
    }
}

fn version_file_stem(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn url_hash(url: &url::Url) -> u64 {
    // FNV-1a 64：仅用于区分同一版本的下载 URL，不用于安全校验。
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.as_str().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn part_path(
    app: &AppHandle,
    version: &str,
    url: &url::Url,
) -> Result<std::path::PathBuf, AppError> {
    let st = app.state::<AppState>();
    let dir = st.settings.lock_or_recover().data_directory.clone();
    Ok(std::path::PathBuf::from(dir).join("updates").join(format!(
        "{}-{:.016x}.part",
        version_file_stem(version),
        url_hash(url)
    )))
}

/// `.part` 旁的元数据侧车路径：`<name>.part.json`。
fn sidecar_path(part: &std::path::Path) -> std::path::PathBuf {
    let mut os = part.as_os_str().to_os_string();
    os.push(".json");
    std::path::PathBuf::from(os)
}

fn part_from_sidecar(sidecar: &std::path::Path) -> std::path::PathBuf {
    let text = sidecar.to_string_lossy();
    let base = text.strip_suffix(".json").unwrap_or(&text);
    std::path::PathBuf::from(base)
}

/// 先写临时文件再重命名，避免进程中断留下半截 JSON。
fn write_update_sidecar(
    part: &std::path::Path,
    raw_json: &serde_json::Value,
) -> Result<(), AppError> {
    let sidecar = sidecar_path(part);
    if let Some(parent) = sidecar.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::new("update-cache", t!("创建下载目录失败: %{err}", err = e)))?;
    }
    let data = serde_json::to_vec(raw_json)
        .map_err(|e| AppError::new("update-cache", t!("序列化更新元数据失败: %{err}", err = e)))?;
    let tmp = sidecar.with_extension("json.tmp");
    std::fs::write(&tmp, data)
        .map_err(|e| AppError::new("update-cache", t!("写入更新元数据失败: %{err}", err = e)))?;
    if sidecar.exists() {
        let _ = std::fs::remove_file(&sidecar);
    }
    std::fs::rename(&tmp, &sidecar)
        .map_err(|e| AppError::new("update-cache", t!("保存更新元数据失败: %{err}", err = e)))?;
    Ok(())
}

/// 解析 `Content-Range: bytes start-end/total`，`*` 表示总长度未知。
pub fn parse_content_range(header: &str) -> Option<u64> {
    let rest = header.trim().strip_prefix("bytes ")?;
    let (_, total) = rest.split_once('/')?;
    if total == "*" {
        return None;
    }
    total.parse::<u64>().ok()
}

pub fn progress_percent(downloaded: u64, total: Option<u64>) -> f32 {
    match total {
        Some(t) if t > 0 => ((downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32,
        _ => 0.0,
    }
}

/// 启动可断点续传的后台下载，立即返回；完成后发 `update://progress` 的 ready 事件。
#[tauri::command]
pub async fn start_update_download(app: AppHandle) -> Result<(), AppError> {
    if UPDATE_DOWNLOADING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    let prepared = async {
        let (update, method) = check_with_methods(&app).await?;
        let url = rewrite_asset_url(&update.download_url, method)?;
        let part = part_path(&app, &update.version, &url)?;
        write_update_sidecar(&part, &update.raw_json)?;
        Ok::<_, AppError>((update, url))
    }
    .await;
    match prepared {
        Ok((update, url)) => {
            tauri::async_runtime::spawn(async move {
                download_update(app, update, url).await;
                UPDATE_DOWNLOADING.store(false, Ordering::Release);
            });
            Ok(())
        }
        Err(e) => {
            UPDATE_DOWNLOADING.store(false, Ordering::Release);
            Err(e)
        }
    }
}

fn emit_download_error(app: &AppHandle, version: &str, message: impl Into<String>) {
    emit_progress(
        app,
        &DownloadProgress::new(UpdateStage::Error, version, 0, None, Some(message.into())),
    );
}

async fn download_update(app: AppHandle, update: Update, url: url::Url) {
    let version = update.version.clone();
    let part = match part_path(&app, &version, &url) {
        Ok(p) => p,
        Err(e) => {
            emit_download_error(&app, &version, e.message);
            return;
        }
    };
    if let Some(parent) = part.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            emit_download_error(&app, &version, format!("创建下载目录失败: {e}"));
            return;
        }
    }
    let client = reqwest::Client::new();
    for attempt in 1..=MAX_DOWNLOAD_ATTEMPTS {
        let existing = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let mut builder = client.get(url.clone());
        if existing > 0 {
            builder = builder.header("Range", format!("bytes={existing}-"));
        }
        let mut resp = match builder.send().await {
            Ok(r) => r,
            Err(e) => {
                log::warn!("更新包请求失败（第 {attempt} 次）: {e}");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };
        let status = resp.status();
        if status.as_u16() == 416 && existing > 0 {
            // 可能已完整下载，先校验；若不通过则清空重来。
            if verify_part(&app, &update, &version, &part) {
                return;
            }
            let _ = std::fs::remove_file(&part);
            continue;
        }
        if !status.is_success() {
            log::warn!("更新包下载失败 HTTP {status}（第 {attempt} 次）");
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        let mut start = existing;
        if status.as_u16() == 200 && existing > 0 {
            // 服务端忽略 Range：从头重写而不是把新内容追加到旧断点后面。
            start = 0;
            if let Err(e) = std::fs::write(&part, b"") {
                emit_download_error(&app, &version, format!("重置断点失败: {e}"));
                return;
            }
        }
        let cl = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let total = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range)
            .or_else(|| cl.map(|n| start + n));
        let mut file = match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
        {
            Ok(f) => f,
            Err(e) => {
                emit_download_error(&app, &version, format!("打开下载文件失败: {e}"));
                return;
            }
        };
        let mut downloaded = start;
        let mut last_emit = downloaded;
        let mut last_at = Instant::now();
        emit_progress(
            &app,
            &DownloadProgress::new(
                UpdateStage::Downloading,
                version.clone(),
                downloaded,
                total,
                None,
            ),
        );
        let mut stream_err = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        stream_err = Some(format!("写入下载文件失败: {e}"));
                        break;
                    }
                    downloaded += chunk.len() as u64;
                    if downloaded - last_emit >= PROGRESS_STEP_BYTES
                        || last_at.elapsed() >= Duration::from_millis(300)
                    {
                        emit_progress(
                            &app,
                            &DownloadProgress::new(
                                UpdateStage::Downloading,
                                version.clone(),
                                downloaded,
                                total,
                                None,
                            ),
                        );
                        last_emit = downloaded;
                        last_at = Instant::now();
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    stream_err = Some(format!("下载中断，保留断点: {e}"));
                    break;
                }
            }
        }
        drop(file);
        if let Some(msg) = stream_err {
            log::warn!("更新包下载中断（第 {attempt} 次）: {msg}");
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        emit_progress(
            &app,
            &DownloadProgress::new(
                UpdateStage::Downloading,
                version.clone(),
                downloaded,
                Some(downloaded),
                None,
            ),
        );
        if verify_part(&app, &update, &version, &part) {
            return;
        }
        let _ = std::fs::remove_file(&part);
    }
    emit_download_error(&app, &version, "下载重试次数已用尽，请稍后重试");
}

/// 离线校验给定 Update 与缓存字节；不联网，通过后发出 ready 事件。
fn verify_part(app: &AppHandle, update: &Update, version: &str, part: &std::path::Path) -> bool {
    let bytes = match std::fs::read(part) {
        Ok(b) if !b.is_empty() => b,
        _ => return false,
    };
    if update.version != version || update.verify(&bytes).is_err() {
        return false;
    }
    emit_progress(
        app,
        &DownloadProgress::new(
            UpdateStage::Ready,
            version,
            bytes.len() as u64,
            Some(bytes.len() as u64),
            None,
        ),
    );
    true
}

/// 扫描 updates 目录中与指定版本匹配、且 .part 与侧车成对存在的候选，按文件名排序。
fn collect_install_candidates(dir: &std::path::Path, version: &str) -> Vec<std::path::PathBuf> {
    let stem = version_file_stem(version);
    let prefix = format!("{stem}-");
    let mut sidecars: Vec<std::path::PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.starts_with(&prefix)
                    && name.ends_with(".part.json")
                    && part_from_sidecar(p).is_file()
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    sidecars.sort();
    sidecars
}

/// 只用本地缓存安装：先按请求版本筛选，再离线校验与安装，不发起网络请求。
fn install_from_candidates(app: &AppHandle, version: &str) -> Result<(), AppError> {
    let dir = {
        let st = app.state::<AppState>();
        std::path::PathBuf::from(st.settings.lock_or_recover().data_directory.clone())
            .join("updates")
    };
    let sidecars = collect_install_candidates(&dir, version);
    if sidecars.is_empty() {
        return Err(AppError::new(
            "update-install",
            t!("更新包尚未下载完成，请重新下载"),
        ));
    }
    let updater = app
        .updater_builder()
        .build()
        .map_err(|e| AppError::new("update-init", t!("初始化更新器失败: %{err}", err = e)))?;
    let mut saw_current = false;
    let mut last_err: Option<AppError> = None;
    for sidecar in sidecars {
        let raw_text = std::fs::read_to_string(&sidecar).map_err(|e| {
            AppError::new(
                "update-install",
                t!("读取更新缓存元数据失败: %{err}", err = e),
            )
        })?;
        let raw_json: serde_json::Value = serde_json::from_str(&raw_text).map_err(|e| {
            AppError::new(
                "update-install",
                t!("解析更新缓存元数据失败: %{err}", err = e),
            )
        })?;
        let restored = updater.restore_update(raw_json).map_err(|e| {
            AppError::new("update-install", t!("恢复更新元数据失败: %{err}", err = e))
        })?;
        let Some(update) = restored else {
            // restore_update 返回 None 表示当前应用版本已不低于该发布。
            saw_current = true;
            continue;
        };
        if update.version != version {
            return Err(AppError::new(
                "update-install",
                t!("可用更新版本已变化，请重新下载"),
            ));
        }
        let part = part_from_sidecar(&sidecar);
        let bytes = std::fs::read(&part).map_err(|e| {
            AppError::new(
                "update-install",
                t!("读取已下载更新包失败: %{err}", err = e),
            )
        })?;
        if let Err(e) = update.verify(&bytes) {
            last_err = Some(AppError::new(
                "update-install",
                t!("更新包签名校验失败: %{err}", err = e),
            ));
            continue;
        }
        update
            .install(&bytes)
            .map_err(|e| AppError::new("update-install", t!("安装更新失败: %{err}", err = e)))?;
        return Ok(());
    }
    if let Some(err) = last_err {
        return Err(err);
    }
    if saw_current {
        return Err(AppError::new(
            "update-latest",
            t!("当前版本已是最新，无需安装"),
        ));
    }
    Err(AppError::new(
        "update-install",
        t!("找不到可安装的更新包，请重新下载"),
    ))
}

/// 从已校验的 `.part` 缓存离线安装；Windows 上会启动安装程序并退出当前进程。
#[tauri::command]
pub async fn install_downloaded_update(app: AppHandle, version: String) -> Result<(), AppError> {
    if UPDATE_DOWNLOADING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(AppError::new("update-busy", t!("更新正在处理中，请稍候")));
    }
    let result = install_from_candidates(&app, &version);
    UPDATE_DOWNLOADING.store(false, Ordering::Release);
    result
}

/// 自动检查的纯调度状态：模式切换重置，失败按 60/120/300 秒退避，成功才推进状态。
#[derive(Debug, Default)]
struct AutoCheckSchedule {
    mode: String,
    login_checked: bool,
    failures: u32,
    next_retry_at: Option<Instant>,
}

impl AutoCheckSchedule {
    fn decide(
        &mut self,
        mode: &str,
        current_hour: u32,
        configured_hour: u32,
        today: &str,
        last_date: &str,
        now: Instant,
    ) -> bool {
        if self.mode != mode {
            self.mode = mode.to_string();
            self.login_checked = false;
            self.failures = 0;
            self.next_retry_at = None;
        }
        if self.next_retry_at.is_some_and(|retry_at| now < retry_at) {
            return false;
        }
        match mode {
            "login" => !self.login_checked,
            "daily" => current_hour >= configured_hour && last_date != today,
            _ => false,
        }
    }

    fn on_success(&mut self) {
        self.failures = 0;
        self.next_retry_at = None;
        if self.mode == "login" {
            self.login_checked = true;
        }
    }

    fn on_failure(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        let index = (self.failures as usize)
            .saturating_sub(1)
            .min(RETRY_BACKOFF_SECS.len() - 1);
        let delay = Duration::from_secs(RETRY_BACKOFF_SECS[index]);
        self.next_retry_at = Some(now + delay);
    }
}

/// 自动检查调度（在 setup 中启动，不依赖主窗口与 WebView）。
pub fn start_update_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let mut schedule = AutoCheckSchedule::default();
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
            if schedule.decide(
                &mode,
                Local::now().hour(),
                hour,
                &today,
                &last_date,
                Instant::now(),
            ) {
                if run_auto_check(&app).await {
                    schedule.on_success();
                    remember_update_attempt(&app, Some(&today), None);
                } else {
                    schedule.on_failure(Instant::now());
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(SCHEDULER_TICK_SECS)).await;
        }
    });
}

/// 返回检查是否明确成功（发现更新或已是最新）；失败不写检查日期，由调度器退避重试。
async fn run_auto_check(app: &AppHandle) -> bool {
    let (update, _method) = match check_with_methods(app).await {
        Ok(v) => v,
        Err(AppError {
            code: "update-latest",
            ..
        }) => return true,
        Err(e) => {
            log::warn!("自动检查更新失败（静默）: {e}");
            return false;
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
        crate::update_toast::show_update_available(app, &update.version);
    }
    true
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

    #[test]
    fn content_range_解析总长度与未知长度() {
        assert_eq!(parse_content_range("bytes 100-199/500"), Some(500));
        assert_eq!(parse_content_range("bytes 100-199/*"), None);
        assert_eq!(parse_content_range("invalid"), None);
    }

    #[test]
    fn 进度百分比始终落在零到一百() {
        assert_eq!(progress_percent(50, Some(200)), 25.0);
        assert_eq!(progress_percent(300, Some(200)), 100.0);
        assert_eq!(progress_percent(50, None), 0.0);
    }

    #[test]
    fn 版本文件名只保留安全字符且不同链接哈希不同() {
        assert_eq!(version_file_stem("0.10.0-beta.1"), "0.10.0-beta.1");
        assert_eq!(version_file_stem("a/b\\c"), "a_b_c");
        let a = url::Url::parse("https://github.com/a.exe").unwrap();
        let b = url::Url::parse("https://gh-proxy.com/https://github.com/a.exe").unwrap();
        assert_ne!(url_hash(&a), url_hash(&b));
    }

    #[test]
    fn 更新阶段序列化为前端约定的字符串() {
        assert_eq!(
            serde_json::to_string(&UpdateStage::Downloading).unwrap(),
            "\"downloading\""
        );
        assert_eq!(
            serde_json::to_string(&UpdateStage::Ready).unwrap(),
            "\"ready\""
        );
        assert_eq!(
            serde_json::to_string(&UpdateStage::Error).unwrap(),
            "\"error\""
        );
    }

    #[test]
    fn 下载进度构造时计算百分比() {
        let known = DownloadProgress::new(UpdateStage::Downloading, "0.10.0", 50, Some(200), None);
        assert_eq!(known.percent, 25.0);
        let unknown = DownloadProgress::new(UpdateStage::Downloading, "0.10.0", 50, None, None);
        assert_eq!(unknown.percent, 0.0);
    }

    #[test]
    fn 侧车路径与解析互为逆操作() {
        let part = std::path::PathBuf::from("updates/0.10.0-abc.part");
        let sidecar = sidecar_path(&part);
        assert_eq!(
            sidecar,
            std::path::PathBuf::from("updates/0.10.0-abc.part.json")
        );
        assert_eq!(part_from_sidecar(&sidecar), part);
    }

    #[test]
    fn 候选扫描只返回版本匹配且成对存在的侧车并排序() {
        let dir =
            std::env::temp_dir().join(format!("aut-update-candidates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "0.10.0-zzz.part",
            "0.10.0-zzz.part.json",
            "0.10.0-aaa.part",
            "0.10.0-aaa.part.json",
            "0.10.0-missing.part.json",
            "0.10.0-nosidecar.part",
            "0.11.0-bbb.part",
            "0.11.0-bbb.part.json",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let found: Vec<String> = collect_install_candidates(&dir, "0.10.0")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(found, vec!["0.10.0-aaa.part.json", "0.10.0-zzz.part.json"]);
        let other: Vec<String> = collect_install_candidates(&dir, "0.11.0")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(other, vec!["0.11.0-bbb.part.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 自动检查每日仅在到点且今日未查时触发() {
        let base = Instant::now();
        let mut schedule = AutoCheckSchedule::default();
        assert!(!schedule.decide("daily", 7, 8, "2026-12-29", "", base));
        assert!(schedule.decide("daily", 8, 8, "2026-12-29", "", base));
        assert!(!schedule.decide("daily", 9, 8, "2026-12-29", "2026-12-29", base));
    }

    #[test]
    fn 自动检查失败按六十秒一百二十秒三百秒退避封顶() {
        let base = Instant::now();
        let mut schedule = AutoCheckSchedule::default();
        assert!(schedule.decide("daily", 9, 8, "2026-12-29", "", base));
        schedule.on_failure(base);
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(59)
        ));
        assert!(schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(60)
        ));
        schedule.on_failure(base + Duration::from_secs(60));
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(179)
        ));
        assert!(schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(180)
        ));
        schedule.on_failure(base + Duration::from_secs(180));
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(479)
        ));
        assert!(schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(480)
        ));
        schedule.on_failure(base + Duration::from_secs(480));
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(779)
        ));
        assert!(schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(780)
        ));
    }

    #[test]
    fn 自动检查失败不写日期且成功后今日不再重复() {
        let base = Instant::now();
        let mut schedule = AutoCheckSchedule::default();
        assert!(schedule.decide("daily", 9, 8, "2026-12-29", "", base));
        schedule.on_failure(base);
        assert!(schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(60)
        ));
        schedule.on_success();
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "2026-12-29",
            base + Duration::from_secs(60)
        ));
        assert_eq!(schedule.failures, 0);
        assert!(schedule.next_retry_at.is_none());
    }

    #[test]
    fn 自动检查登录模式成功一次后不再重复且模式切换重置() {
        let base = Instant::now();
        let mut schedule = AutoCheckSchedule::default();
        assert!(schedule.decide("login", 0, 8, "2026-12-29", "", base));
        schedule.on_success();
        assert!(!schedule.decide("login", 0, 8, "2026-12-29", "", base));
        assert!(schedule.decide("daily", 9, 8, "2026-12-29", "", base));
        schedule.on_failure(base);
        assert!(!schedule.decide(
            "daily",
            9,
            8,
            "2026-12-29",
            "",
            base + Duration::from_secs(1)
        ));
        assert!(schedule.decide(
            "login",
            0,
            8,
            "2026-12-29",
            "2026-12-29",
            base + Duration::from_secs(1)
        ));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn 测试清单入口仅接受回环地址() {
        let http = parse_test_manifest_url("http://127.0.0.1:8765/latest.json")
            .unwrap()
            .unwrap();
        assert_eq!(http.as_str(), "http://127.0.0.1:8765/latest.json");
        assert!(parse_test_manifest_url("   ").unwrap().is_none());
        assert!(
            parse_test_manifest_url("https://localhost:8443/latest.json")
                .unwrap()
                .is_some()
        );
        assert!(
            parse_test_manifest_url("http://[::1]:8765/latest.json")
                .unwrap()
                .is_some()
        );
        assert!(parse_test_manifest_url("https://example.com/latest.json").is_err());
        assert!(parse_test_manifest_url("http://192.168.1.10/latest.json").is_err());
        assert!(parse_test_manifest_url("ftp://127.0.0.1/latest.json").is_err());
        assert!(parse_test_manifest_url("not a url").is_err());
    }
}
