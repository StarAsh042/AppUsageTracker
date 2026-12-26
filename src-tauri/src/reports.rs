// 报表与维护：数据库维护（完整性检查 + VACUUM + WAL 截断）、周报导出、
// 以及「Top 标题 / Top 网页」两个排行榜。从 lib.rs 整体搬出，行为不变。

use chrono::Local;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use tracker_core::category::CategoryResolver;
use tracker_core::fmt::fmt_hms;

use crate::dashboard::build_dashboard;
use crate::error::AppError;
use crate::sync::MutexExt;
use crate::AppState;

#[derive(Serialize, Clone)]
pub(crate) struct DbMaintenance {
    pub(crate) integrity: String,
    pub(crate) vacuum_ok: bool,
    pub(crate) page_count: i64,
    pub(crate) freelist: i64,
    pub(crate) page_size: i64,
    /// VACUUM 之后又把 WAL 截断了一次：-wal 在没有它的情况下可能比主库还大。
    pub(crate) checkpoint_ok: bool,
    /// VACUUM + checkpoint 之后的主库字节数，用于在设置页给出可对比的数字。
    pub(crate) db_bytes: i64,
}

#[tauri::command]
pub(crate) fn db_maintenance(state: State<AppState>) -> Result<DbMaintenance, AppError> {
    let st = state.store.lock_or_recover();
    let integrity: String = st
        .pragma("PRAGMA integrity_check")
        .map_err(|e| AppError::new("db", e.to_string()))?;
    let vacuum_ok = st.vacuum().is_ok();
    // VACUUM 会把 WAL 里残留的页一并回写，紧接着做一次 truncate 模式的
    // checkpoint 才能真正把 -wal 收回 1 MiB 以内（journal_size_limit 见 store::open）。
    let checkpoint_ok = st.checkpoint().is_ok();
    let (page_size, page_count, freelist) = st
        .db_stats()
        .map_err(|e| AppError::new("db", e.to_string()))?;
    Ok(DbMaintenance {
        integrity,
        vacuum_ok,
        page_count,
        freelist,
        page_size,
        checkpoint_ok,
        db_bytes: page_size * page_count,
    })
}

#[tauri::command]
pub(crate) fn export_weekly_report(app: AppHandle) -> Result<String, AppError> {
    let to = Local::now().format("%Y-%m-%d").to_string();
    let from = (Local::now() - chrono::Duration::days(6))
        .format("%Y-%m-%d")
        .to_string();
    let data = build_dashboard(&app, &from, &to)?;

    let mut md = String::new();
    md.push_str(&format!("# 使用周报（{from} ~ {to}）\n\n"));
    md.push_str(&format!(
        "- 总活跃：**{}**\n- 日均：**{}**\n- 应用数：{}\n\n",
        fmt_hms(data.total_active_seconds),
        fmt_hms(data.total_active_seconds / 7.0),
        data.apps.len()
    ));
    md.push_str("## 分类占比\n\n| 分类 | 时长 | 占比 |\n|---|---:|---:|\n");
    for c in &data.categories {
        md.push_str(&format!(
            "| {} | {} | {:.1}% |\n",
            c.name,
            fmt_hms(c.seconds),
            c.percent
        ));
    }
    md.push_str("\n## 应用 Top 15\n\n| # | 应用 | 分类 | 时长 | 占比 |\n|---|---|---|---:|---:|\n");
    for (i, a) in data.apps.iter().take(15).enumerate() {
        md.push_str(&format!(
            "| {} | {} | {} | {} | {:.1}% |\n",
            i + 1,
            a.display_name,
            a.category,
            fmt_hms(a.active_seconds),
            a.percent
        ));
    }
    md.push_str("\n## 每日活跃\n\n| 日期 | 时长 |\n|---|---:|\n");
    for t in &data.trend {
        md.push_str(&format!("| {} | {} |\n", t.date, fmt_hms(t.seconds)));
    }

    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    let file = dir.join(format!("使用周报_{from}_{to}.md"));
    std::fs::write(&file, md)?;
    Ok(file.to_string_lossy().to_string())
}

#[derive(Serialize, Clone)]
pub(crate) struct TopTitle {
    pub(crate) app_key: String,
    pub(crate) display_name: String,
    pub(crate) category: String,
    pub(crate) title: String,
    pub(crate) seconds: f64,
}

#[tauri::command]
pub(crate) fn get_top_titles(
    app: AppHandle,
    from: String,
    to: String,
    limit: i64,
) -> Result<Vec<TopTitle>, AppError> {
    let state = app.state::<AppState>();
    let resolver = app.state::<AppState>().resolver.lock_or_recover().clone();
    let aliases_map = state.settings.lock_or_recover().app_display_names.clone();
    let (rows, daily) = {
        let st = state.store.lock_or_recover();
        let rows = st
            .top_titles(&from, &to, limit.clamp(1, 200))
            .map_err(|e| AppError::new("db", e.to_string()))?;
        let daily = st
            .query_daily(&from, &to)
            .map_err(|e| AppError::new("db", e.to_string()))?;
        (rows, daily)
    };
    // 一次查每日聚合，按 app_key 建索引，避免对每条标题行重复全范围查询。
    let mut names = std::collections::HashMap::new();
    for r in daily {
        if !r.display_name.is_empty() {
            names.entry(r.app_key).or_insert(r.display_name);
        }
    }
    Ok(build_top_titles(rows, &names, &aliases_map, &resolver))
}

/// 把 Top 标题行与一次查询得到的日聚合名称、别名、分类规则组装成结果。
fn build_top_titles(
    rows: Vec<(String, String, f64)>,
    names: &std::collections::HashMap<String, String>,
    aliases_map: &std::collections::HashMap<String, String>,
    resolver: &CategoryResolver,
) -> Vec<TopTitle> {
    rows.into_iter()
        .map(|(app_key, title, seconds)| {
            // 行所属应用可能已被排除/删除——标题表同步清理过，直接呈现即可
            let display = names
                .get(&app_key)
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| {
                    app_key
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or(&app_key)
                        .trim_end_matches(".exe")
                        .to_string()
                });
            let display = aliases_map.get(&app_key).cloned().unwrap_or(display);
            let category = resolver.resolve(&display, &display, &app_key);
            TopTitle {
                app_key,
                display_name: display,
                category,
                title,
                seconds,
            }
        })
        .collect()
}

#[derive(Serialize, Clone)]
pub(crate) struct TopWeb {
    pub(crate) domain: String,
    pub(crate) title: String,
    pub(crate) seconds: f64,
}

#[tauri::command]
pub(crate) fn get_top_web(
    app: AppHandle,
    from: String,
    to: String,
    limit: i64,
) -> Result<Vec<TopWeb>, AppError> {
    let state = app.state::<AppState>();
    let rows = {
        let st = state.store.lock_or_recover();
        st.top_web(&from, &to, limit.clamp(1, 200))
            .map_err(|e| AppError::new("db", e.to_string()))?
    };
    Ok(rows
        .into_iter()
        .map(|(domain, title, seconds)| TopWeb {
            domain,
            title,
            seconds,
        })
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    use tracker_core::settings::CategoryRuleDef;

    #[test]
    fn top_titles_一次组装保留名称回退与别名() {
        let rows = vec![
            ("app/code.exe".into(), "标题1".into(), 10.0),
            ("app/editor.exe".into(), "标题2".into(), 20.0),
            ("app/other.exe".into(), "标题3".into(), 30.0),
        ];
        let names = std::collections::HashMap::from([
            ("app/code.exe".into(), "VS Code".into()),
            ("app/editor.exe".into(), String::new()),
        ]);
        let aliases =
            std::collections::HashMap::from([("app/other.exe".into(), "别名其他".into())]);
        let resolver = CategoryResolver::new(
            vec![CategoryRuleDef {
                name: "开发".into(),
                keywords: vec!["code".into()],
            }],
            std::collections::HashMap::new(),
        );
        let out = build_top_titles(rows, &names, &aliases, &resolver);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].display_name, "VS Code");
        assert_eq!(out[0].category, "开发");
        assert_eq!(out[1].display_name, "editor");
        assert_eq!(out[2].display_name, "别名其他");
        assert_eq!(out[2].seconds, 30.0);
    }
}
