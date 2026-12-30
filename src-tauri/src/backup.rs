//! JSON 备份与恢复：整库导出、按名/按内容恢复、旧备份兼容。
//!
//! 从 lib.rs 整体搬出（拆分第七步），行为不变。
use chrono::Local;
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tracker_core::models::{
    DailyUsage, ForegroundInterval, StateInterval, TitleInterval, WebInterval,
};

use crate::AppState;
use crate::commands::open_path;
use crate::error::AppError;
use crate::sync::MutexExt;

/// 当前备份格式版本；v2 起包含窗口标题与网页区间，旧备份仍可恢复（缺省为空）。
const BACKUP_VERSION: u32 = 2;

#[derive(Debug, Serialize, Deserialize)]
struct BackupFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    exported_at: String,
    daily: Vec<DailyUsage>,
    #[serde(default)]
    intervals: Vec<ForegroundInterval>,
    #[serde(default)]
    states: Vec<StateInterval>,
    #[serde(default)]
    titles: Vec<TitleInterval>,
    #[serde(default)]
    web: Vec<WebInterval>,
}

/// 备份脱敏：只剔除标题与网页明细，日聚合/前台区间/状态区间照常保留。
fn redact_sensitive_rows(
    titles: &mut Vec<TitleInterval>,
    web: &mut Vec<WebInterval>,
    redact: bool,
) {
    if redact {
        titles.clear();
        web.clear();
    }
}

fn backups_dir(data_dir: &str) -> std::path::PathBuf {
    std::path::Path::new(data_dir).join("backups")
}

#[tauri::command]
pub(crate) fn export_backup_json(app: AppHandle) -> Result<String, AppError> {
    let state = app.state::<AppState>();
    let (data_dir, keep, redact_sensitive) = {
        let settings = state.settings.lock_or_recover();
        (
            settings.data_directory.clone(),
            settings.backup_keep,
            settings.backup_redact_sensitive,
        )
    };
    let (daily, intervals, states, mut titles, mut web) = {
        let st = state.store.lock_or_recover();
        (
            st.query_daily("0000-01-01", "9999-12-31")
                .map_err(|e| AppError::new("db", e.to_string()))?,
            st.query_intervals("0000-01-01", "9999-12-31")
                .map_err(|e| AppError::new("db", e.to_string()))?,
            st.query_state_intervals("0000-01-01", "9999-12-31")
                .map_err(|e| AppError::new("db", e.to_string()))?,
            st.query_title_intervals("0000-01-01", "9999-12-31")
                .map_err(|e| AppError::new("db", e.to_string()))?,
            st.query_web_intervals("0000-01-01", "9999-12-31")
                .map_err(|e| AppError::new("db", e.to_string()))?,
        )
    };
    let dir = backups_dir(&data_dir);
    std::fs::create_dir_all(&dir)?;
    redact_sensitive_rows(&mut titles, &mut web, redact_sensitive);
    let path = dir.join(format!(
        "backup_{}.json",
        Local::now().format("%Y%m%d_%H%M%S")
    ));
    let file = BackupFile {
        version: BACKUP_VERSION,
        exported_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        daily,
        intervals,
        states,
        titles,
        web,
    };
    std::fs::write(&path, serde_json::to_string(&file)?)?;
    // 先落盘再修剪：写失败就直接返回，老的几份一份都不动。
    let keep = (keep as usize).min(tracker_core::settings::MAX_BACKUP_KEEP as usize);
    prune_old_backups(&dir, keep);
    Ok(path.to_string_lossy().to_string())
}

/// 解析备份名到 backups 目录内的 .json 文件，拒绝路径逃逸与非法文件名。
fn backup_path(data_dir: &str, name: &str) -> Result<std::path::PathBuf, AppError> {
    if name.is_empty()
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || !name.to_lowercase().ends_with(".json")
    {
        return Err(AppError::new("backup-name", t!("非法备份名")));
    }
    let dir = backups_dir(data_dir);
    let path = dir.join(name);
    if path.parent() != Some(dir.as_path()) {
        return Err(AppError::new("backup-name", t!("非法备份名")));
    }
    Ok(path)
}

/// 删除指定备份文件（防路径逃逸：仅允许 backups 目录内的 json）。
#[tauri::command]
pub(crate) fn delete_backup(app: AppHandle, name: String) -> Result<(), AppError> {
    let state = app.state::<AppState>();
    let data_dir = state.settings.lock_or_recover().data_directory.clone();
    let path = backup_path(&data_dir, &name)?;
    std::fs::remove_file(&path)?;
    Ok(())
}

/// 解析备份文本：格式对不对、版本能不能落。
///
/// 与写库分开是为了能单独测：恢复最怕的不是写失败，而是把不认识的备份当成
/// 空备份写进去，把用户现有的数据清掉。
fn parse_backup(text: &str) -> Result<BackupFile, AppError> {
    let backup: BackupFile = serde_json::from_str(text).map_err(|e| {
        AppError::new(
            "backup-format",
            t!("备份文件不是有效的应用备份（%{err}）", err = e),
        )
    })?;
    if backup.version > BACKUP_VERSION {
        return Err(AppError::new(
            "backup-version",
            t!(
                "备份文件版本 %{found} 高于当前支持的版本 %{supported}，请升级应用后再恢复",
                found = backup.version,
                supported = BACKUP_VERSION
            ),
        ));
    }
    Ok(backup)
}

/// 共用恢复逻辑：清空当前库与内存态 → 写入备份 → 通知所有视图重新拉数据。
fn apply_backup(app: &AppHandle, text: &str, label: &str) -> Result<String, AppError> {
    let backup = parse_backup(text)?;
    let state = app.state::<AppState>();
    {
        let st = state.store.lock_or_recover();
        // 先按 store → 内存态顺序持锁，再写库；失败时内存态原样保留，可安全重试。
        let mut agg = state.aggregator.lock_or_recover();
        let mut web_open = state.web_open.lock_or_recover();
        let mut web_pending = state.web_pending.lock_or_recover();
        let mut notified = state.notified_limits.lock_or_recover();
        // 五张表在同一个事务里清空并写回，避免上万条明细逐条隐式提交长时间占用 store 锁
        st.restore_replace(
            &backup.daily,
            &backup.intervals,
            &backup.states,
            &backup.titles,
            &backup.web,
        )
        .map_err(|e| AppError::new("db", e.to_string()))?;
        // 写库成功后才清内存态；持锁期间监控线程无法把替换前的快照写进新库。
        agg.daily.clear();
        agg.pending_intervals.clear();
        agg.pending_state_intervals.clear();
        agg.pending_title_intervals.clear();
        web_open.take();
        web_pending.clear();
        notified.clear();
        state
            .store_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    let _ = app.emit("app://data", ());
    Ok(format!(
        "已从 {} 恢复 {} 条日聚合 / {} 条明细",
        label,
        backup.daily.len(),
        backup.intervals.len()
    ))
}

/// 打开备份目录（不存在则先创建）。
#[tauri::command]
pub(crate) fn open_backup_dir(app: AppHandle) -> Result<(), AppError> {
    let data_dir = app
        .state::<AppState>()
        .settings
        .lock_or_recover()
        .data_directory
        .clone();
    let dir = backups_dir(&data_dir);
    std::fs::create_dir_all(&dir)?;
    open_path(dir.to_string_lossy().to_string())
}

/// 恢复数据目录 backups/ 里指定的备份。
#[tauri::command]
pub(crate) fn restore_backup_named(app: AppHandle, name: String) -> Result<String, AppError> {
    let data_dir = app
        .state::<AppState>()
        .settings
        .lock_or_recover()
        .data_directory
        .clone();
    let path = backup_path(&data_dir, &name)?;
    let text = std::fs::read_to_string(&path)?;
    apply_backup(&app, &text, &name)
}

/// 恢复从任意位置选择的备份 JSON（前端读取文件内容后传入）。
#[tauri::command]
pub(crate) fn restore_backup_content(app: AppHandle, content: String) -> Result<String, AppError> {
    apply_backup(&app, &content, "所选文件")
}

#[tauri::command]
pub(crate) fn import_backup_json(app: AppHandle) -> Result<String, AppError> {
    let data_dir = app
        .state::<AppState>()
        .settings
        .lock_or_recover()
        .data_directory
        .clone();
    let dir = backups_dir(&data_dir);
    let (path, label) = select_latest_backup(&dir)?;
    let text = std::fs::read_to_string(&path)?;
    apply_backup(&app, &text, &label)
}

/// 只从备份目录里挑最近一份合法备份名，避免把用户放进来的其它 .json 当备份恢复。
fn select_latest_backup(dir: &std::path::Path) -> Result<(std::path::PathBuf, String), AppError> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| AppError::new("backup-missing", t!("没有可导入的备份: %{err}", err = e)))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_backup_file_name)
        })
        .collect();
    files.sort();
    let path = files
        .pop()
        .ok_or_else(|| AppError::new("backup-missing", t!("没有可导入的备份")))?;
    let label = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok((path, label))
}

/// 只认导出时写出的 `backup_YYYYmmdd_HHMMSS.json`，避免误删目录里别的东西。
fn is_backup_file_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    let Some(stamp) = stem.strip_prefix("backup_") else {
        return false;
    };
    stamp.len() == 15
        && stamp.chars().enumerate().all(
            |(i, c)| {
                if i == 8 { c == '_' } else { c.is_ascii_digit() }
            },
        )
}

/// 按文件名时间戳由新到旧排列备份名。时间戳等长且字段对齐，字符串序即时间序。
fn sorted_backup_names(dir: &std::path::Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| is_backup_file_name(n))
        .collect();
    names.sort();
    names.reverse();
    names
}

/// 只保留最近 `keep` 份备份，更早的删除并逐个记日志。返回被删掉的文件名。
///
/// 与写备份分开是为了能单独测：写失败时不该动老备份，删错文件也不该由导出来承担。
fn prune_old_backups(dir: &std::path::Path, keep: usize) -> Vec<String> {
    if keep == 0 {
        return vec![];
    }
    let names = sorted_backup_names(dir);
    let doomed: Vec<String> = names.into_iter().skip(keep).collect();
    for name in &doomed {
        let path = dir.join(name);
        match std::fs::remove_file(&path) {
            Ok(()) => log::info!("已删除超出保留份数的旧备份 {}", name),
            Err(e) => log::warn!("删除旧备份 {} 失败：{}", name, e),
        }
    }
    doomed
}

#[tauri::command]
pub(crate) fn list_backups(app: AppHandle) -> Vec<String> {
    let state = app.state::<AppState>();
    let data_dir = state.settings.lock_or_recover().data_directory.clone();
    let Ok(entries) = std::fs::read_dir(backups_dir(&data_dir)) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names.reverse();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_backup(version: u32) -> String {
        format!(
            r#"{{"version":{version},"exported_at":"2026-01-01 00:00:00","daily":[{{"usage_date":"2026-01-01","app_key":"c:/a.exe","process_name":"a","display_name":"A","exe_path":"C:/a.exe","active_seconds":12.5}}],"intervals":[],"states":[],"titles":[],"web":[]}}"#
        )
    }

    /// 造一个只有备份文件的临时目录，用完即删。
    fn temp_backup_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("aut-prune-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("应能建临时目录");
        dir
    }

    fn touch(dir: &std::path::Path, name: &str) {
        std::fs::write(dir.join(name), b"{}").expect("应能写占位文件");
    }

    #[test]
    fn 只认导出写出的备份名() {
        assert!(is_backup_file_name("backup_20260101_120000.json"));
        assert!(
            !is_backup_file_name("backup_20260101_12000.json"),
            "位数不对"
        );
        assert!(
            !is_backup_file_name("backup_2026010a_120000.json"),
            "非数字"
        );
        assert!(
            !is_backup_file_name("notes_20260101_120000.json"),
            "前缀不符"
        );
        assert!(
            !is_backup_file_name("backup_20260101_120000.txt"),
            "后缀不符"
        );
    }

    #[test]
    fn 超出保留份数时删掉最旧的一份() {
        let dir = temp_backup_dir("keep");
        let keep = 10usize;
        for i in 1..=keep {
            touch(&dir, &format!("backup_202601{:02}_120000.json", i));
        }
        assert_eq!(sorted_backup_names(&dir).len(), keep, "先放满 N 份");
        // 第 11 份：最旧的 20260101 应被删掉。
        touch(&dir, "backup_20260111_120000.json");
        let removed = prune_old_backups(&dir, keep);
        assert_eq!(removed, vec!["backup_20260101_120000.json".to_string()]);
        let left = sorted_backup_names(&dir);
        assert_eq!(left.len(), keep, "应只剩 10 份");
        assert!(
            !left.iter().any(|n| n == "backup_20260101_120000.json"),
            "最旧的应被删掉"
        );
        assert_eq!(left[0], "backup_20260111_120000.json", "最新的排最前");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 目录里混着别的文件不会被删() {
        let dir = temp_backup_dir("mixed");
        for i in 1..=3 {
            touch(&dir, &format!("backup_202602{:02}_120000.json", i));
        }
        touch(&dir, "readme.txt");
        touch(&dir, "backup_notes.json");
        let removed = prune_old_backups(&dir, 1);
        assert_eq!(removed.len(), 2, "只删两份旧备份");
        assert!(dir.join("readme.txt").exists(), "非备份文件应保留");
        assert!(dir.join("backup_notes.json").exists(), "名字不符的应保留");
        assert_eq!(sorted_backup_names(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 份数不够时不删任何东西() {
        let dir = temp_backup_dir("under");
        touch(&dir, "backup_20260301_120000.json");
        touch(&dir, "backup_20260302_120000.json");
        assert!(prune_old_backups(&dir, 10).is_empty(), "不足 10 份不应删");
        assert_eq!(sorted_backup_names(&dir).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 零份视为关闭修剪而不是清空全部() {
        let dir = temp_backup_dir("zero");
        touch(&dir, "backup_20260401_120000.json");
        assert!(prune_old_backups(&dir, 0).is_empty());
        assert_eq!(sorted_backup_names(&dir).len(), 1, "0 份不该清空目录");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 正常备份能读出内容与版本() {
        let b = parse_backup(&good_backup(BACKUP_VERSION)).expect("应能解析");
        assert_eq!(b.version, BACKUP_VERSION, "版本应原样读回");
        assert_eq!(b.daily.len(), 1, "日聚合应读出一条");
        assert_eq!(b.daily[0].app_key, "c:/a.exe");
        assert_eq!(b.daily[0].active_seconds, 12.5);
    }

    #[test]
    fn 版本高于当前支持的备份被拒绝而不是当空备份() {
        let err = parse_backup(&good_backup(BACKUP_VERSION + 1)).expect_err("高版本应被拒绝");
        assert_eq!(err.code, "backup-version", "应给出可判定的 code");
        assert!(
            err.message.contains("请升级应用"),
            "应告诉用户怎么办，实际: {}",
            err.message
        );
    }

    #[test]
    fn 不是备份的文件不会被当成空备份() {
        for bad in ["not json", "{}", r#"{"daily":"x"}"#] {
            let err = parse_backup(bad).expect_err("坏文件应被拒绝: {bad}");
            assert_eq!(err.code, "backup-format", "输入 {bad} 应报格式错误");
        }
    }

    #[test]
    fn 旧备份缺省字段时按空处理() {
        // v0 的备份没有 titles/web 这些字段，恢复时不能因此报错。
        let text = r#"{"version":0,"daily":[]}"#;
        let b = parse_backup(text).expect("旧备份应能解析");
        assert_eq!(b.version, 0);
        assert!(b.intervals.is_empty() && b.titles.is_empty() && b.web.is_empty());
    }

    #[test]
    fn 非法备份名一律拒绝() {
        let dir = "C:/data";
        for bad in [
            "",
            "../evil.json",
            "a/b.json",
            "a\\b.json",
            "c:evil.json",
            "backup.txt",
        ] {
            let err = backup_path(dir, bad).expect_err("应拒绝: {bad}");
            assert_eq!(err.code, "backup-name", "输入 {bad:?} 应报非法备份名");
        }
    }

    #[test]
    fn 导入只挑最近一份合法备份名() {
        let dir = temp_backup_dir("latest");
        touch(&dir, "backup_20260101_120000.json");
        touch(&dir, "backup_20260808_235959.json");
        touch(&dir, "notes_20261231_000000.json");
        let (path, label) = select_latest_backup(&dir).expect("应挑到最新合法备份");
        assert_eq!(label, "backup_20260808_235959.json");
        assert_eq!(path, dir.join(&label));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn 目录里只有非备份文件时导入报缺失() {
        let dir = temp_backup_dir("only-stray");
        touch(&dir, "notes.json");
        assert_eq!(
            select_latest_backup(&dir).unwrap_err().code,
            "backup-missing"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn 备份脱敏只清标题与网页明细() {
        let mut titles = vec![TitleInterval {
            app_key: "a.exe".into(),
            title: "机密".into(),
            start_time: "2026-01-01 09:00:00".into(),
            end_time: "2026-01-01 09:01:00".into(),
            duration_seconds: 60.0,
        }];
        let mut web = vec![WebInterval {
            domain: "private.example".into(),
            title: "私密".into(),
            start_time: "2026-01-01 09:00:00".into(),
            end_time: "2026-01-01 09:01:00".into(),
            duration_seconds: 60.0,
        }];
        redact_sensitive_rows(&mut titles, &mut web, true);
        assert!(titles.is_empty() && web.is_empty());

        titles.push(TitleInterval {
            app_key: "a.exe".into(),
            title: "公开".into(),
            start_time: "2026-01-01 09:00:00".into(),
            end_time: "2026-01-01 09:01:00".into(),
            duration_seconds: 60.0,
        });
        redact_sensitive_rows(&mut titles, &mut web, false);
        assert_eq!(titles.len(), 1);
        assert_eq!(titles[0].title, "公开");
    }

    #[test]
    fn 正常备份名落在备份目录内() {
        let path = backup_path("C:/data", "backup_20260101_000000.json").expect("合法名字应通过");
        assert!(path.starts_with("C:/data"), "必须落在数据目录下: {path:?}");
        assert!(
            path.to_string_lossy().contains("backups"),
            "必须落在 backups 子目录: {path:?}"
        );
    }
}
