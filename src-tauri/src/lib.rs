// Rust 2024 迁移阶段保持原有嵌套 if 写法，不引入 let chains。
#![allow(clippy::collapsible_if)]

mod api_server;
mod app_meta;
mod apps;
mod autostart;
mod backup;
mod commands;
mod dashboard;
mod error;
mod ext_install;
mod live;
mod logging;
mod monitor;
mod reports;
mod settings;
mod sync;
mod timeline;
mod tray;
mod update;
mod update_toast;
mod version_info;
mod windows;

rust_i18n::i18n!("locales", fallback = "zh-CN");

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Duration;

use chrono::Local;
use rust_i18n::t;
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Emitter, Manager, RunEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tracker_core::aggregator::UsageAggregator;
use tracker_core::category::CategoryResolver;
use tracker_core::models::{DailyUsage, WebInterval};
use tracker_core::settings::TrackerSettings;
use tracker_core::store::SqliteStore;

use crate::error::AppError;
use crate::sync::MutexExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ApiProbe {
    http_status: Option<u16>,
    ok: bool,
}

fn probe_api(enabled: bool, port: u16) -> ApiProbe {
    if !enabled {
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }

    let addr = match format!("127.0.0.1:{port}").to_socket_addrs() {
        Ok(mut addrs) => match addrs.next() {
            Some(addr) => addr,
            None => {
                return ApiProbe {
                    http_status: None,
                    ok: false,
                };
            }
        },
        Err(e) => {
            log::warn!("smoke api 地址解析失败: {e}");
            return ApiProbe {
                http_status: None,
                ok: false,
            };
        }
    };
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_secs(1)) {
        Ok(stream) => stream,
        Err(e) => {
            log::warn!("smoke api 连接失败({addr}): {e}");
            return ApiProbe {
                http_status: None,
                ok: false,
            };
        }
    };
    if let Err(e) = stream.set_read_timeout(Some(Duration::from_secs(2))) {
        log::warn!("smoke api 设置读超时失败: {e}");
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }
    if let Err(e) = stream.set_write_timeout(Some(Duration::from_secs(2))) {
        log::warn!("smoke api 设置写超时失败: {e}");
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }

    let request = b"GET /api/version HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    if let Err(e) = stream.write_all(request) {
        log::warn!("smoke api 请求发送失败: {e}");
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }

    let mut buffer = [0u8; 512];
    let read = match stream.read(&mut buffer) {
        Ok(n) => n,
        Err(e) => {
            log::warn!("smoke api 读取响应失败: {e}");
            return ApiProbe {
                http_status: None,
                ok: false,
            };
        }
    };
    if read == 0 {
        log::warn!("smoke api 响应为空");
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }
    if read == buffer.len() {
        log::warn!("smoke api 首行超过读取缓冲");
        return ApiProbe {
            http_status: None,
            ok: false,
        };
    }

    let text = String::from_utf8_lossy(&buffer[..read]);
    let status = match text.lines().next().and_then(parse_http_status) {
        Some(status) => status,
        None => {
            log::warn!("smoke api 首行无法解析: {:?}", text.lines().next());
            return ApiProbe {
                http_status: None,
                ok: false,
            };
        }
    };
    let ok = (200..300).contains(&status);
    if !ok {
        log::warn!("smoke api 返回非 2xx 状态: {status}");
    }
    ApiProbe {
        http_status: Some(status),
        ok,
    }
}

fn parse_http_status(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    let version = parts.next()?;
    if version != "HTTP/1.0" && version != "HTTP/1.1" {
        return None;
    }
    parts.next()?.parse().ok()
}

/// 全局应用状态（Tauri managed state）。
struct AppState {
    settings: Mutex<TrackerSettings>,
    aggregator: Mutex<UsageAggregator>,
    store: Mutex<SqliteStore>,
    user_paused: AtomicBool,
    notified_limits: Mutex<HashSet<String>>,
    tray: Mutex<Option<tray::TrayHandles>>,
    tray_icon: Mutex<Option<TrayIcon<tauri::Wry>>>,
    /// 悬浮窗展开态锚点（物理坐标），贴边收起/展开围绕它，避免循环漂移。
    widget_anchor: Mutex<(i32, i32)>,
    /// 悬浮窗尺寸动画进行中（动画期间的 Moved 不回写锚点）。
    widget_anim: AtomicBool,
    /// 本地 API 上次生效配置（enabled, port）。
    api_last: Mutex<Option<(bool, u16)>>,
    /// 数据库被整体替换（恢复备份 / 切换数据目录）的代际；落库前比对，丢弃替换前拍下的旧快照。
    store_epoch: AtomicU64,
    /// 浏览器心跳当前打开段（domain, title, start）。
    web_open: Mutex<Option<(String, String, chrono::DateTime<Local>)>>,
    /// 浏览器心跳待写入明细。
    web_pending: Mutex<Vec<WebInterval>>,
    /// 分类解析器缓存（save_settings 时重建，避免每秒克隆规则）。
    resolver: Mutex<std::sync::Arc<CategoryResolver>>,
}

// ---------- 入口 ----------

#[cfg_attr(mobile, tauri_mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show_main(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    // 每次触发时读当前设置（支持自定义组合）
                    let (main_hk_s, widget_hk_s) = {
                        let st = app.state::<AppState>();
                        let s = st.settings.lock_or_recover();
                        (s.hotkey_main.clone(), s.hotkey_widget.clone())
                    };
                    if is_hotkey(&main_hk_s, shortcut) {
                        windows::toggle_main(app);
                    } else if is_hotkey(&widget_hk_s, shortcut) {
                        let st = app.state::<AppState>();
                        let visible = app
                            .get_webview_window("widget")
                            .map(|w| w.is_visible().unwrap_or(false))
                            .unwrap_or(false);
                        settings::set_widget_visible(app, !visible);
                        let guard = st.tray.lock_or_recover();
                        if let Some(h) = guard.as_ref() {
                            let _ = h.widget_toggle.set_checked(!visible);
                        }
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            dashboard::get_dashboard,
            dashboard::get_lightweight_stats,
            live::get_live_status,
            settings::get_settings,
            settings::save_settings,
            settings::set_paused,
            settings::set_app_category,
            settings::save_category_rules,
            commands::export_csv,
            commands::clear_all_data,
            settings::list_available_categories,
            commands::open_path,
            commands::get_app_version,
            windows::show_widget_menu,
            windows::set_widget_collapsed,
            windows::update_widget_settings,
            windows::toggle_widget,
            windows::close_widget,
            timeline::get_timeline,
            windows::toggle_main_window,
            apps::get_app_detail,
            settings::exclude_app,
            settings::set_app_display_name,
            update::check_update,
            update::start_update_download,
            update::install_downloaded_update,
            reports::get_top_titles,
            reports::get_top_web,
            ext_install::get_extension_path,
            ext_install::open_browser_ext_page,
            ext_install::smart_install_extension,
            reports::db_maintenance,
            backup::delete_backup,
            reports::export_weekly_report,
            apps::scan_installed_apps,
            backup::export_backup_json,
            backup::import_backup_json,
            backup::list_backups,
            backup::open_backup_dir,
            backup::restore_backup_named,
            backup::restore_backup_content,
        ])
        .setup(|app| {
            let (settings, load_event, load_issues) = settings::load_settings();
            logging::init(&settings.data_directory);
            // 读盘失败发生在日志就绪之前，攒到这里一起写，否则这些线索会消失。
            for issue in &load_issues {
                log::warn!("{issue}");
            }
            log::info!(
                "启动 v{}，数据目录 {}",
                env!("CARGO_PKG_VERSION"),
                settings.data_directory
            );
            std::fs::create_dir_all(&settings.data_directory)?;
            let db_path = settings::db_path(&settings.data_directory);
            let store = match SqliteStore::open(&db_path) {
                Ok(store) => store,
                Err(first) => {
                    log::error!("打开数据库失败: {first}");
                    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
                    match tracker_core::store::quarantine_db(&db_path, &stamp) {
                        Ok(dest) => {
                            log::error!(
                                "已将损坏的数据库改名到 {}，继续用新库启动",
                                dest.display()
                            );
                            let rebuilt = SqliteStore::open(&db_path).map_err(|e| {
                                AppError::new(
                                    "db",
                                    t!("重建数据库失败，已保留损坏文件: %{err}", err = e),
                                )
                            })?;
                            let _ = app
                                .handle()
                                .notification()
                                .builder()
                                .title(t!("数据库损坏"))
                                .body(t!(
                                    "「%{file}」无法打开，已改名保留，统计将继续写入新数据库。",
                                    file = dest.file_name().unwrap_or_default().to_string_lossy()
                                ))
                                .show();
                            rebuilt
                        }
                        Err(e) => {
                            return Err(AppError::new(
                                "db",
                                t!(
                                    "打开数据库失败，且无法改名留档 %{path}: %{err}",
                                    path = db_path.as_str(),
                                    err = e
                                ),
                            )
                            .into());
                        }
                    }
                }
            };

            // 排除名单 = 用户配置 + 自身（始终排除）
            let mut excluded: HashSet<String> =
                settings.excluded_app_keys.iter().cloned().collect();
            if let Ok(self_exe) = std::env::current_exe() {
                excluded.insert(self_exe.to_string_lossy().to_lowercase());
            }

            // 启动时把今日已有记录载入内存，保证后续绝对覆盖式 flush 不丢数据
            let today = Local::now().format("%Y-%m-%d").to_string();
            let mut agg = UsageAggregator::new(settings.idle_threshold_seconds as f64, excluded);
            let rows = store
                .query_daily(&today, &today)
                .map_err(|e| AppError::new("db", e.to_string()))?;
            for r in rows {
                // 剔除修复前误记的自身历史行（内存 + 库）
                if r.process_name.to_lowercase() == *monitor::self_stem() {
                    let _ = store.delete_app_rows(&r.app_key);
                    continue;
                }
                agg.daily
                    .insert(format!("{}|{}", r.usage_date, r.app_key), r);
            }

            let resolver = std::sync::Arc::new(CategoryResolver::new(
                settings.category_rules.clone(),
                settings.app_category_overrides.clone(),
            ));
            app.manage(AppState {
                settings: Mutex::new(settings),
                aggregator: Mutex::new(agg),
                store: Mutex::new(store),
                user_paused: AtomicBool::new(false),
                notified_limits: Mutex::new(HashSet::new()),
                tray: Mutex::new(None),
                tray_icon: Mutex::new(None),
                widget_anchor: Mutex::new((12, 12)),
                widget_anim: AtomicBool::new(false),
                api_last: Mutex::new(None),
                store_epoch: AtomicU64::new(0),
                web_open: Mutex::new(None),
                web_pending: Mutex::new(Vec::new()),
                resolver: Mutex::new(resolver),
            });

            let handle = app.handle().clone();
            // 配置读取出过问题的话，到这里才有通知通道可用。
            settings::report_load_event(&handle, load_event);
            // 老版本写进 HKCU Run 的是裸 exe 路径（无引号、无标记）。这里按当前
            // 设置再写一次，把历史值就地规范化成 "exe" --autostart 的形式。
            if handle
                .state::<AppState>()
                .settings
                .lock_or_recover()
                .start_with_windows
            {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = autostart::set(true, &exe.to_string_lossy());
                }
            }
            settings::apply_locale(&handle);
            tray::build_tray(&handle)?;
            apply_hotkeys(&handle);
            windows::setup_main_window(&handle);
            // 主窗口在 tauri.conf.json 里是 visible:false，此前只有二次启动
            // （single_instance 回调）或托盘点击才会点亮它：开过悬浮窗再重启、
            // 或从托盘隐藏后重启时，主界面根本不出现。这里补一次显式显示。
            // 例外：--smoke 是无界面监控模式，--autostart 是开机自启 —— 后者
            // 应安安静静常驻托盘与悬浮窗，不该每次开机都弹一个窗口出来。
            let args: Vec<String> = std::env::args().collect();
            let headless = args
                .iter()
                .any(|a| a == "--smoke" || a == autostart::AUTOSTART_FLAG);
            if !headless {
                windows::show_main(&handle);
            }

            let show_widget = {
                let st = handle.state::<AppState>();
                st.settings.lock_or_recover().show_floating_widget
            };
            if show_widget {
                windows::create_widget_window(&handle)?;
                windows::setup_widget_clamp(&handle);
                let _ = handle.emit("widget://visibility", true);
                if handle
                    .state::<AppState>()
                    .settings
                    .lock_or_recover()
                    .widget
                    .edge_snap
                {
                    if let Some(w) = handle.get_webview_window("widget") {
                        windows::collapse_widget(&handle, &w);
                    }
                }
            }

            monitor::purge_expired(&handle);
            api_server::spawn_api_server(&handle);
            update::start_update_scheduler(handle.clone());
            update_toast::init_update_toasts(&handle);

            // --smoke N：无界面监控 N 秒后落库、写摘要并退出（供自动化验证）
            if let Some(secs) = std::env::args()
                .nth(
                    std::env::args()
                        .position(|a| a == "--smoke")
                        .map(|i| i + 1)
                        .unwrap_or(usize::MAX),
                )
                .and_then(|v| v.parse::<u64>().ok())
            {
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(secs.max(1)));
                    monitor::flush_state(&h);
                    let st = h.state::<AppState>();
                    let _ = st.store.lock_or_recover().checkpoint();
                    let (total, apps) = {
                        let agg = st.aggregator.lock_or_recover();
                        let today = Local::now().format("%Y-%m-%d").to_string();
                        let rows: Vec<&DailyUsage> = agg
                            .daily
                            .values()
                            .filter(|d| d.usage_date == today)
                            .collect();
                        (
                            rows.iter().map(|d| d.active_seconds).sum::<f64>(),
                            rows.len(),
                        )
                    };
                    let probe = {
                        let s = st.settings.lock_or_recover();
                        probe_api(s.api_enabled, s.api_port)
                    };
                    let report = serde_json::json!({
                        "mode": "smoke",
                        "seconds": secs,
                        "today_total_seconds": total,
                        "apps": apps,
                        "api_http_status": probe.http_status,
                        "api_ok": probe.ok,
                        "healthy": total > 0.0 && apps > 0 && probe.ok,
                    });
                    let dir = {
                        let s = st.settings.lock_or_recover();
                        s.data_directory.clone()
                    };
                    let path = std::path::Path::new(&dir).join("smoke-report.json");
                    match serde_json::to_string_pretty(&report) {
                        Ok(json) => {
                            if let Err(e) = std::fs::write(&path, json) {
                                log::error!("smoke report write failed: {e}");
                            }
                        }
                        Err(e) => log::error!("smoke report serialize failed: {e}"),
                    }
                    println!("smoke-report: {}", path.display());
                    if report["healthy"].as_bool().unwrap_or(false) {
                        h.exit(0);
                    } else {
                        h.exit(3);
                    }
                });
            }
            monitor::spawn_monitor(handle.clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(event, RunEvent::Exit) {
                if let Some(w) = app.get_webview_window("main") {
                    if let (Ok(p), Ok(s)) = (w.outer_position(), w.outer_size()) {
                        let state = app.state::<AppState>();
                        let mut settings = state.settings.lock_or_recover();
                        settings.window.main = tracker_core::settings::WindowGeometry {
                            x: p.x,
                            y: p.y,
                            width: s.width,
                            height: s.height,
                        };
                    }
                }
                if let Some(w) = app.get_webview_window("widget") {
                    let expanded = !app
                        .state::<AppState>()
                        .widget_anim
                        .load(std::sync::atomic::Ordering::Relaxed);
                    if expanded {
                        if let (Ok(p), Ok(s)) = (w.outer_position(), w.outer_size()) {
                            let state = app.state::<AppState>();
                            let mut settings = state.settings.lock_or_recover();
                            settings.window.widget = tracker_core::settings::WindowGeometry {
                                x: p.x,
                                y: p.y,
                                width: s.width,
                                height: s.height,
                            };
                        }
                    }
                }
                let _ = settings::save_settings_file(app);
            }
        });
}

/// 这次按下的快捷键是否就是设置里这个组合。
///
/// 设置字符串可能被手工改坏，解析失败就当没配这个热键。以前这里用的是
/// expect，一次无效配置会让整个热键回调 panic。
pub(crate) fn is_hotkey(configured: &str, pressed: &Shortcut) -> bool {
    configured.parse::<Shortcut>().ok().as_ref() == Some(pressed)
}

/// 全局热键注册（设置开关）。
pub(crate) fn apply_hotkeys(app: &AppHandle) {
    let (enabled, main_hk_s, widget_hk_s) = {
        let st = app.state::<AppState>();
        let s = st.settings.lock_or_recover();
        (
            s.hotkeys_enabled,
            s.hotkey_main.clone(),
            s.hotkey_widget.clone(),
        )
    };
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if !enabled {
        return;
    }
    // 解析与注册失败都在这里报一次：热键无效是用户能感知的配置问题，
    // 静默跳过会让人以为按了没反应是别的毛病。
    match main_hk_s.parse::<Shortcut>() {
        Ok(hk) => {
            if let Err(e) = gs.register(hk) {
                log::warn!("主热键注册失败({main_hk_s}): {e}");
            }
        }
        Err(e) => log::warn!("主热键无效({main_hk_s:?})，已跳过: {e}"),
    }
    match widget_hk_s.parse::<Shortcut>() {
        Ok(hk) => {
            if let Err(e) = gs.register(hk) {
                log::warn!("悬浮窗热键注册失败({widget_hk_s}): {e}");
            }
        }
        Err(e) => log::warn!("悬浮窗热键无效({widget_hk_s:?})，已跳过: {e}"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 无效热键设置不会命中() {
        let pressed: Shortcut = "Ctrl+Alt+D".parse().expect("测试用的组合应当可解析");
        assert!(is_hotkey("Ctrl+Alt+D", &pressed), "相同组合应当命中");
        assert!(
            !is_hotkey("", &pressed),
            "空串是无效配置，不能命中更不能 panic"
        );
        assert!(!is_hotkey("Ctrl+Alt+不是键", &pressed), "写坏的值不能命中");
        assert!(!is_hotkey("Ctrl+Alt+W", &pressed), "另一个热键不能误命中");
    }

    #[test]
    fn 解析_http_状态行() {
        assert_eq!(parse_http_status("HTTP/1.1 200 OK"), Some(200));
        assert_eq!(
            parse_http_status("HTTP/1.0 503 Service Unavailable"),
            Some(503)
        );
        assert_eq!(parse_http_status("200 OK"), None);
        assert_eq!(parse_http_status("HTTP/2 200"), None);
        assert_eq!(parse_http_status("HTTP/1.1 nope"), None);
    }

    #[test]
    fn api_关闭时不探测也不算健康() {
        let result = probe_api(false, 0);
        assert_eq!(
            result,
            ApiProbe {
                http_status: None,
                ok: false
            }
        );
    }

    #[test]
    fn api_二状态算健康其他状态记录但不算() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            for status in [200, 503] {
                let (mut stream, _) = listener.accept().expect("accept");
                let response = format!(
                    "HTTP/1.1 {status} test\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                );
                stream.write_all(response.as_bytes()).expect("write");
                let mut request = [0u8; 128];
                let _ = stream.read(&mut request);
            }
        });

        let ok = probe_api(true, port);
        assert_eq!(
            ok,
            ApiProbe {
                http_status: Some(200),
                ok: true
            }
        );
        let bad = probe_api(true, port);
        assert_eq!(
            bad,
            ApiProbe {
                http_status: Some(503),
                ok: false
            }
        );
        server.join().expect("server");
    }
}
