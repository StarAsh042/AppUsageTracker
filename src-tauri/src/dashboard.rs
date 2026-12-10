//! 仪表盘 / 周报共用的数据聚合：把 daily 表与内存实时数据合成前端要的结构。
//!
//! 从 lib.rs 整体搬出（拆分第八步），行为不变。
use std::collections::HashMap;

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tracker_core::models::DailyUsage;

use crate::app_meta;
use crate::error::AppError;
use crate::settings::display_alias;
use crate::sync::MutexExt;
use crate::AppState;

#[derive(Serialize, Clone)]
pub(crate) struct DashboardApp {
    pub(crate) app_key: String,
    pub(crate) display_name: String,
    pub(crate) process_name: String,
    pub(crate) exe_path: String,
    pub(crate) icon_data_url: Option<String>,
    pub(crate) zh_name: Option<String>,
    pub(crate) category: String,
    pub(crate) active_seconds: f64,
    pub(crate) percent: f64,
}

#[derive(Serialize, Clone)]
pub(crate) struct DashboardCategory {
    pub(crate) name: String,
    pub(crate) seconds: f64,
    pub(crate) percent: f64,
}

#[derive(Serialize, Clone)]
pub(crate) struct DashboardTrendPoint {
    pub(crate) date: String,
    pub(crate) seconds: f64,
    /// 当日效率评分（0-100，仅当存在已标记性质的分类时才有值）
    pub(crate) score: Option<f64>,
}

#[derive(Serialize, Clone)]
pub(crate) struct DashboardData {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) total_active_seconds: f64,
    pub(crate) top_app: Option<String>,
    pub(crate) apps: Vec<DashboardApp>,
    pub(crate) categories: Vec<DashboardCategory>,
    pub(crate) trend: Vec<DashboardTrendPoint>,
}

#[tauri::command]
pub(crate) fn get_dashboard(
    app: AppHandle,
    from: String,
    to: String,
) -> Result<DashboardData, AppError> {
    build_dashboard(&app, &from, &to)
}

/// 日历热力图 / 对比页专用的轻量聚合结果。
///
/// 与 [`DashboardData`] 不同：不携带应用图标、中文名、效率评分等字段，
/// 后端按 (日期) / (应用) / (分类) 直接聚合出前端所需字段，省掉逐应用
/// 图标提取（PNG→base64）与逐日期效率评分这两项主要开销。
#[derive(Serialize, Clone)]
pub(crate) struct LightweightStats {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) total_active_seconds: f64,
    /// 按日累计活跃秒数，按日期升序。
    pub(crate) trend: Vec<DailyTotal>,
    /// 按应用累计活跃秒数，按秒数降序。
    pub(crate) apps: Vec<AppTotal>,
    /// 按分类累计活跃秒数，按秒数降序。
    pub(crate) categories: Vec<CategoryTotal>,
}

#[derive(Serialize, Clone)]
pub(crate) struct DailyTotal {
    pub(crate) date: String,
    pub(crate) seconds: f64,
}

#[derive(Serialize, Clone)]
pub(crate) struct AppTotal {
    pub(crate) app_key: String,
    pub(crate) display_name: String,
    pub(crate) category: String,
    pub(crate) active_seconds: f64,
}

#[derive(Serialize, Clone)]
pub(crate) struct CategoryTotal {
    pub(crate) name: String,
    pub(crate) seconds: f64,
}

#[tauri::command]
pub(crate) fn get_lightweight_stats(
    app: AppHandle,
    from: String,
    to: String,
) -> Result<LightweightStats, AppError> {
    let state = app.state::<AppState>();
    let resolver = app.state::<AppState>().resolver.lock_or_recover().clone();

    // 从库里读取区间原始行，但随后在内存中按 key 聚合；只有今日内存数据
    // 需要按 (日期,应用) 覆盖同键库数据。为减少锁持有时间，先一次性取出。
    let mut by_key: HashMap<String, DailyUsage> = {
        let st = state.store.lock_or_recover();
        st.query_daily(&from, &to)
            .map_err(|e| AppError::new("db", e.to_string()))?
            .into_iter()
            .map(|r| (format!("{}|{}", r.usage_date, r.app_key), r))
            .collect()
    };
    {
        let agg = state.aggregator.lock_or_recover();
        for (k, v) in &agg.daily {
            if v.usage_date.as_str() >= from.as_str() && v.usage_date.as_str() <= to.as_str() {
                by_key.insert(k.clone(), v.clone());
            }
        }
    }

    struct Acc {
        display_name: String,
        category: String,
        seconds: f64,
    }
    let mut by_app: HashMap<String, Acc> = HashMap::new();
    let mut by_date: HashMap<String, f64> = HashMap::new();
    let mut by_cat: HashMap<String, f64> = HashMap::new();
    let mut total = 0.0;
    for (_, r) in by_key {
        let cat = resolver.resolve(&r.display_name, &r.process_name, &r.exe_path);
        total += r.active_seconds;
        *by_date.entry(r.usage_date.clone()).or_insert(0.0) += r.active_seconds;
        *by_cat.entry(cat.clone()).or_insert(0.0) += r.active_seconds;
        let e = by_app.entry(r.app_key.clone()).or_insert(Acc {
            display_name: r.display_name.clone(),
            category: cat,
            seconds: 0.0,
        });
        e.seconds += r.active_seconds;
        if e.display_name.is_empty() {
            e.display_name = r.display_name.clone();
        }
    }

    let mut apps: Vec<AppTotal> = by_app
        .into_iter()
        .map(|(app_key, e)| AppTotal {
            app_key: app_key.clone(),
            display_name: display_alias(
                &state.settings.lock_or_recover(),
                &app_key,
                &e.display_name,
            ),
            category: e.category,
            active_seconds: e.seconds,
        })
        .collect();
    apps.sort_by(|a, b| {
        b.active_seconds
            .partial_cmp(&a.active_seconds)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut categories: Vec<CategoryTotal> = by_cat
        .into_iter()
        .map(|(name, seconds)| CategoryTotal { name, seconds })
        .collect();
    categories.sort_by(|a, b| {
        b.seconds
            .partial_cmp(&a.seconds)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut trend: Vec<DailyTotal> = by_date
        .into_iter()
        .map(|(date, seconds)| DailyTotal { date, seconds })
        .collect();
    trend.sort_by(|a, b| a.date.cmp(&b.date));

    Ok(LightweightStats {
        from,
        to,
        total_active_seconds: total,
        trend,
        apps,
        categories,
    })
}

pub(crate) fn build_dashboard(
    app: &AppHandle,
    from: &str,
    to: &str,
) -> Result<DashboardData, AppError> {
    let state = app.state::<AppState>();
    let resolver = app.state::<AppState>().resolver.lock_or_recover().clone();

    let store_rows = {
        let st = state.store.lock_or_recover();
        st.query_daily(from, to)
            .map_err(|e| AppError::new("db", e.to_string()))?
    };
    let mut by_key: HashMap<String, DailyUsage> = store_rows
        .into_iter()
        .map(|r| (format!("{}|{}", r.usage_date, r.app_key), r))
        .collect();
    {
        // 今日内存实时数据覆盖库中同键数据
        let agg = state.aggregator.lock_or_recover();
        for (k, v) in &agg.daily {
            if v.usage_date.as_str() >= from && v.usage_date.as_str() <= to {
                by_key.insert(k.clone(), v.clone());
            }
        }
    }

    struct AggApp {
        display_name: String,
        process_name: String,
        exe_path: String,
        seconds: f64,
    }
    let nature = {
        let s = state.settings.lock_or_recover();
        s.category_nature.clone()
    };
    let mut per_app: HashMap<String, AggApp> = HashMap::new();
    let mut trend: HashMap<String, f64> = HashMap::new();
    // 每日每分类秒数（算当日效率评分）
    let mut day_cat: HashMap<(String, String), f64> = HashMap::new();
    let mut total = 0.0;
    for (_, r) in by_key {
        let e = per_app.entry(r.app_key.clone()).or_insert(AggApp {
            display_name: r.display_name.clone(),
            process_name: r.process_name.clone(),
            exe_path: r.exe_path.clone(),
            seconds: 0.0,
        });
        e.seconds += r.active_seconds;
        if e.display_name.is_empty() {
            e.display_name = r.display_name.clone();
            e.exe_path = r.exe_path.clone();
        }
        *trend.entry(r.usage_date.clone()).or_insert(0.0) += r.active_seconds;
        let cat = resolver.resolve(&r.display_name, &r.process_name, &r.exe_path);
        *day_cat.entry((r.usage_date.clone(), cat)).or_insert(0.0) += r.active_seconds;
        total += r.active_seconds;
    }
    let day_score = |date: &str| -> Option<f64> {
        let mut marked = 0.0;
        let mut weighted = 0.0;
        for ((d, cat), secs) in &day_cat {
            if d != date {
                continue;
            }
            match nature.get(cat).map(|x| x.as_str()) {
                Some("productive") => {
                    marked += secs;
                    weighted += secs;
                }
                Some("distracting") => marked += secs,
                _ => {}
            }
        }
        if marked < 1.0 {
            None
        } else {
            Some((weighted / marked * 100.0 * 10.0).round() / 10.0)
        }
    };

    let mut apps: Vec<DashboardApp> = per_app
        .into_iter()
        .map(|(app_key, e)| {
            let category = resolver.resolve(&e.display_name, &e.process_name, &e.exe_path);
            let shown = {
                let s = state.settings.lock_or_recover();
                display_alias(&s, &app_key, &e.display_name)
            };
            let icon_data_url = app_meta::icon_data_url(&e.exe_path);
            let zh_name = app_meta::chinese_name(&e.exe_path, &e.process_name, &e.display_name);
            DashboardApp {
                app_key,
                display_name: shown,
                process_name: e.process_name,
                exe_path: e.exe_path,
                icon_data_url,
                zh_name,
                category,
                active_seconds: e.seconds,
                percent: if total > 0.0 {
                    e.seconds / total * 100.0
                } else {
                    0.0
                },
            }
        })
        .collect();
    apps.sort_by(|a, b| {
        b.active_seconds
            .partial_cmp(&a.active_seconds)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut cats: HashMap<String, f64> = HashMap::new();
    for a in &apps {
        *cats.entry(a.category.clone()).or_insert(0.0) += a.active_seconds;
    }
    let mut categories: Vec<DashboardCategory> = cats
        .into_iter()
        .map(|(name, seconds)| DashboardCategory {
            name,
            seconds,
            percent: if total > 0.0 {
                seconds / total * 100.0
            } else {
                0.0
            },
        })
        .collect();
    categories.sort_by(|a, b| {
        b.seconds
            .partial_cmp(&a.seconds)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut trend: Vec<DashboardTrendPoint> = trend
        .into_iter()
        .map(|(date, seconds)| DashboardTrendPoint {
            score: day_score(&date),
            date,
            seconds,
        })
        .collect();
    trend.sort_by(|a, b| a.date.cmp(&b.date));

    let top_app = apps.first().map(|a| a.display_name.clone());
    Ok(DashboardData {
        from: from.to_string(),
        to: to.to_string(),
        total_active_seconds: total,
        top_app,
        apps,
        categories,
        trend,
    })
}
