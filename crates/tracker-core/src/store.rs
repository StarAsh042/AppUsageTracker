use crate::models::*;
use std::collections::HashSet;

/// SQLite 持久化（rusqlite，WAL 模式）。
pub struct SqliteStore {
    conn: rusqlite::Connection,
}

/// 把打不开的数据库连同 WAL/SHM 旁文件改名留档。
///
/// 先挪旁文件，避免旧页被带入随后新建的空库。任何一步挪不动就返回错误，
/// 由调用者决定怎么退出。`stamp` 由调用者给，多次启动不会覆盖彼此的留档。
pub fn quarantine_db(path: &str, stamp: &str) -> std::io::Result<std::path::PathBuf> {
    let main = std::path::PathBuf::from(path);
    for suffix in ["-wal", "-shm"] {
        let mut side = main.clone().into_os_string();
        side.push(suffix);
        let side = std::path::PathBuf::from(side);
        if !side.exists() {
            continue;
        }
        let mut dest = side.clone().into_os_string();
        dest.push(format!(".corrupt-{stamp}"));
        std::fs::rename(&side, std::path::PathBuf::from(dest))?;
    }
    let mut dest = main.clone().into_os_string();
    dest.push(format!(".corrupt-{stamp}"));
    let dest = std::path::PathBuf::from(dest);
    std::fs::rename(&main, &dest)?;
    Ok(dest)
}

impl SqliteStore {
    pub fn open(path: &str) -> Result<Self, rusqlite::Error> {
        let conn = rusqlite::Connection::open(path)?;
        conn.execute_batch(
            // journal_size_limit：checkpoint 之后把 -wal 截断到 1 MiB。没有它时
            // 自动 checkpoint 只把 WAL 置零复用，文件长度会一直停在水位最高点
            // （实测一个 3.7 MB 的主库旁挂着 7.3 MB 的 usage.db-wal）。
            // wal_autocheckpoint 是 SQLite 默认值，这里显式写出来表明我们在依赖它。
            "PRAGMA journal_mode=WAL;
             PRAGMA wal_autocheckpoint=1000;
             PRAGMA journal_size_limit=1048576;
             CREATE TABLE IF NOT EXISTS ForegroundIntervals (
                 Id INTEGER PRIMARY KEY AUTOINCREMENT,
                 AppKey TEXT NOT NULL, ProcessName TEXT NOT NULL,
                 DisplayName TEXT NOT NULL, ExePath TEXT NOT NULL,
                 StartTime TEXT NOT NULL, EndTime TEXT NOT NULL, DurationSeconds REAL NOT NULL
             );
             CREATE INDEX IF NOT EXISTS IX_Intervals_App_Start ON ForegroundIntervals(AppKey, StartTime);
             CREATE INDEX IF NOT EXISTS IX_Intervals_Start ON ForegroundIntervals(StartTime);
             CREATE TABLE IF NOT EXISTS DailyAppUsage (
                 UsageDate TEXT NOT NULL, AppKey TEXT NOT NULL,
                 ProcessName TEXT NOT NULL, DisplayName TEXT NOT NULL, ExePath TEXT NOT NULL,
                 ActiveSeconds REAL NOT NULL DEFAULT 0,
                 PRIMARY KEY (UsageDate, AppKey)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS StateIntervals (
                 Id INTEGER PRIMARY KEY AUTOINCREMENT,
                 State TEXT NOT NULL,
                 StartTime TEXT NOT NULL, EndTime TEXT NOT NULL, DurationSeconds REAL NOT NULL
             );
             CREATE INDEX IF NOT EXISTS IX_States_Start ON StateIntervals(StartTime);
             CREATE TABLE IF NOT EXISTS TitleIntervals (
                 Id INTEGER PRIMARY KEY AUTOINCREMENT,
                 AppKey TEXT NOT NULL, Title TEXT NOT NULL,
                 StartTime TEXT NOT NULL, EndTime TEXT NOT NULL, DurationSeconds REAL NOT NULL
             );
             CREATE INDEX IF NOT EXISTS IX_Titles_Start ON TitleIntervals(StartTime);
             CREATE INDEX IF NOT EXISTS IX_Titles_App ON TitleIntervals(AppKey, Title);
             CREATE TABLE IF NOT EXISTS WebIntervals (
                 Id INTEGER PRIMARY KEY AUTOINCREMENT,
                 Domain TEXT NOT NULL, Title TEXT NOT NULL,
                 StartTime TEXT NOT NULL, EndTime TEXT NOT NULL, DurationSeconds REAL NOT NULL
             );
             CREATE INDEX IF NOT EXISTS IX_Web_Start ON WebIntervals(StartTime);
             CREATE INDEX IF NOT EXISTS IX_Web_Domain ON WebIntervals(Domain, Title);",
        )?;
        Ok(Self { conn })
    }

    pub fn save_daily(&self, rows: &[DailyUsage]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO DailyAppUsage (UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (UsageDate, AppKey) DO UPDATE SET ActiveSeconds = ActiveSeconds + excluded.ActiveSeconds",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.usage_date,
                r.app_key,
                r.process_name,
                r.display_name,
                r.exe_path,
                r.active_seconds
            ])?;
        }
        Ok(())
    }

    /// 绝对覆盖式 upsert：以内存聚合值为准（幂等，可重复 flush）。
    pub fn save_daily_replace(&self, rows: &[DailyUsage]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO DailyAppUsage (UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (UsageDate, AppKey) DO UPDATE SET
               ProcessName = excluded.ProcessName,
               DisplayName = excluded.DisplayName,
               ExePath = excluded.ExePath,
               ActiveSeconds = excluded.ActiveSeconds",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.usage_date,
                r.app_key,
                r.process_name,
                r.display_name,
                r.exe_path,
                r.active_seconds
            ])?;
        }
        Ok(())
    }

    pub fn save_intervals(&self, rows: &[ForegroundInterval]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO ForegroundIntervals (AppKey, ProcessName, DisplayName, ExePath, StartTime, EndTime, DurationSeconds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.app_key,
                r.process_name,
                r.display_name,
                r.exe_path,
                r.start_time,
                r.end_time,
                r.duration_seconds
            ])?;
        }
        Ok(())
    }

    pub fn query_daily(&self, from: &str, to: &str) -> Result<Vec<DailyUsage>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds
             FROM DailyAppUsage WHERE UsageDate >= ?1 AND UsageDate <= ?2
             ORDER BY ActiveSeconds DESC",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(DailyUsage {
                usage_date: row.get(0)?,
                app_key: row.get(1)?,
                process_name: row.get(2)?,
                display_name: row.get(3)?,
                exe_path: row.get(4)?,
                active_seconds: row.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn query_intervals(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<ForegroundInterval>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT AppKey, ProcessName, DisplayName, ExePath, StartTime, EndTime, DurationSeconds
             FROM ForegroundIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             ORDER BY StartTime",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(ForegroundInterval {
                app_key: row.get(0)?,
                process_name: row.get(1)?,
                display_name: row.get(2)?,
                exe_path: row.get(3)?,
                start_time: row.get(4)?,
                end_time: row.get(5)?,
                duration_seconds: row.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn save_state_intervals(&self, rows: &[StateInterval]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO StateIntervals (State, StartTime, EndTime, DurationSeconds)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.state,
                r.start_time,
                r.end_time,
                r.duration_seconds
            ])?;
        }
        Ok(())
    }

    pub fn query_state_intervals(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<StateInterval>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT State, StartTime, EndTime, DurationSeconds
             FROM StateIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             ORDER BY StartTime",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(StateInterval {
                state: row.get(0)?,
                start_time: row.get(1)?,
                end_time: row.get(2)?,
                duration_seconds: row.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn save_title_intervals(&self, rows: &[TitleInterval]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO TitleIntervals (AppKey, Title, StartTime, EndTime, DurationSeconds)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.app_key,
                r.title,
                r.start_time,
                r.end_time,
                r.duration_seconds
            ])?;
        }
        Ok(())
    }

    pub fn query_title_intervals(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<TitleInterval>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT AppKey, Title, StartTime, EndTime, DurationSeconds
             FROM TitleIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             ORDER BY StartTime",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(TitleInterval {
                app_key: row.get(0)?,
                title: row.get(1)?,
                start_time: row.get(2)?,
                end_time: row.get(3)?,
                duration_seconds: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Top 标题：按 (应用, 标题) 聚合时长，最近出现时间排序辅助。
    pub fn top_titles(
        &self,
        from: &str,
        to: &str,
        limit: i64,
    ) -> Result<Vec<(String, String, f64)>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT AppKey, Title, SUM(DurationSeconds)
             FROM TitleIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             GROUP BY AppKey, Title
             ORDER BY SUM(DurationSeconds) DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        rows.collect()
    }

    pub fn save_web_intervals(&self, rows: &[WebInterval]) -> Result<(), rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "INSERT INTO WebIntervals (Domain, Title, StartTime, EndTime, DurationSeconds)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for r in rows {
            stmt.execute(rusqlite::params![
                r.domain,
                r.title,
                r.start_time,
                r.end_time,
                r.duration_seconds
            ])?;
        }
        Ok(())
    }

    pub fn query_web_intervals(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<WebInterval>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT Domain, Title, StartTime, EndTime, DurationSeconds
             FROM WebIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             ORDER BY StartTime",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(WebInterval {
                domain: row.get(0)?,
                title: row.get(1)?,
                start_time: row.get(2)?,
                end_time: row.get(3)?,
                duration_seconds: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Top 网页：按 (域名, 标题) 聚合时长。
    pub fn top_web(
        &self,
        from: &str,
        to: &str,
        limit: i64,
    ) -> Result<Vec<(String, String, f64)>, rusqlite::Error> {
        let mut stmt = self.conn.prepare(
            "SELECT Domain, Title, SUM(DurationSeconds)
             FROM WebIntervals
             WHERE substr(StartTime, 1, 10) >= ?1 AND substr(StartTime, 1, 10) <= ?2
             GROUP BY Domain, Title
             ORDER BY SUM(DurationSeconds) DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(rusqlite::params![from, to, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        rows.collect()
    }

    /// 执行 PRAGMA integrity_check；SQL 固定，不接受外部字符串。
    pub fn integrity_check(&self) -> Result<String, rusqlite::Error> {
        self.conn
            .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
    }

    /// 执行单值数值 PRAGMA，仅接受编译期固定语句，避免任意 SQL 穿过边界。
    fn pragma_i64(&self, pragma: &'static str) -> Result<i64, rusqlite::Error> {
        self.conn.query_row(pragma, [], |row| row.get::<_, i64>(0))
    }

    /// VACUUM 整理数据库文件。
    pub fn vacuum(&self) -> Result<(), rusqlite::Error> {
        self.conn.execute_batch("VACUUM;")
    }

    /// 手动 checkpoint 并截断 -wal 文件，返回 (忙标志, WAL 帧数, 已落盘帧数)。
    ///
    /// 自动 checkpoint 只复用 WAL 空间、不缩小文件；再配合 journal_size_limit
    /// 才能在 truncate 模式下真正把 -wal 收回 1 MiB 以内。退出前与「数据库
    /// 维护」按钮都会调它，避免 -wal 长期大于主库。
    pub fn checkpoint(&self) -> Result<(i64, i64, i64), rusqlite::Error> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
    }

    /// 数据库体积统计：(页大小, 总页数, 空闲页数)。
    /// 合并另一处数据目录的库：五张表全部并入，按自然事件键幂等去重，单事务提交。
    ///
    /// 切换数据目录时旧的 `dir_changed` 只迁日聚合与前台区间，且纯 INSERT 会在切回
    /// 已有目录时写出重复明细。这里以目标库为准做合并：日聚合按 (UsageDate, AppKey)
    /// 取较大时长；四张明细表按事件自然键去重，目标已有行优先，同时收敛目标库里
    /// 历史遗留的重复行（保留最小 Id）。不新建 UNIQUE 索引，避免老库带重复行时建索引失败。
    pub fn merge_from(&self, other: &SqliteStore) -> Result<(), rusqlite::Error> {
        // 一次性读出源库五张表，不套日期过滤，避免畸形 StartTime 被 substr(...,1,10) 静默跳过。
        let daily: Vec<DailyUsage> = {
            let mut stmt = other.conn.prepare(
                "SELECT UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds
                 FROM DailyAppUsage",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(DailyUsage {
                    usage_date: row.get(0)?,
                    app_key: row.get(1)?,
                    process_name: row.get(2)?,
                    display_name: row.get(3)?,
                    exe_path: row.get(4)?,
                    active_seconds: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let foreground: Vec<ForegroundInterval> = {
            let mut stmt = other.conn.prepare(
                "SELECT AppKey, ProcessName, DisplayName, ExePath, StartTime, EndTime, DurationSeconds
                 FROM ForegroundIntervals",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ForegroundInterval {
                    app_key: row.get(0)?,
                    process_name: row.get(1)?,
                    display_name: row.get(2)?,
                    exe_path: row.get(3)?,
                    start_time: row.get(4)?,
                    end_time: row.get(5)?,
                    duration_seconds: row.get(6)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let states: Vec<StateInterval> = {
            let mut stmt = other
                .conn
                .prepare("SELECT State, StartTime, EndTime, DurationSeconds FROM StateIntervals")?;
            let rows = stmt.query_map([], |row| {
                Ok(StateInterval {
                    state: row.get(0)?,
                    start_time: row.get(1)?,
                    end_time: row.get(2)?,
                    duration_seconds: row.get(3)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let titles: Vec<TitleInterval> = {
            let mut stmt = other.conn.prepare(
                "SELECT AppKey, Title, StartTime, EndTime, DurationSeconds FROM TitleIntervals",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(TitleInterval {
                    app_key: row.get(0)?,
                    title: row.get(1)?,
                    start_time: row.get(2)?,
                    end_time: row.get(3)?,
                    duration_seconds: row.get(4)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let web: Vec<WebInterval> = {
            let mut stmt = other.conn.prepare(
                "SELECT Domain, Title, StartTime, EndTime, DurationSeconds FROM WebIntervals",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(WebInterval {
                    domain: row.get(0)?,
                    title: row.get(1)?,
                    start_time: row.get(2)?,
                    end_time: row.get(3)?,
                    duration_seconds: row.get(4)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        self.in_transaction(|| {
            // 日聚合：SQLite 的 PK 保证同键唯一，时长取两库较大值，目标库元信息不变。
            {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO DailyAppUsage (UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (UsageDate, AppKey) DO UPDATE SET
                       ActiveSeconds = MAX(DailyAppUsage.ActiveSeconds, excluded.ActiveSeconds)",
                )?;
                for r in &daily {
                    stmt.execute(rusqlite::params![
                        r.usage_date,
                        r.app_key,
                        r.process_name,
                        r.display_name,
                        r.exe_path,
                        r.active_seconds,
                    ])?;
                }
            }

            // 先收敛目标库里历史遗留的重复行，保留最小 Id，再按自然键补入源库缺失的行。
            self.conn.execute_batch(
                "DELETE FROM ForegroundIntervals
                 WHERE Id NOT IN (SELECT MIN(Id) FROM ForegroundIntervals GROUP BY AppKey, StartTime, EndTime);
                 DELETE FROM StateIntervals
                 WHERE Id NOT IN (SELECT MIN(Id) FROM StateIntervals GROUP BY State, StartTime, EndTime);
                 DELETE FROM TitleIntervals
                 WHERE Id NOT IN (SELECT MIN(Id) FROM TitleIntervals GROUP BY AppKey, Title, StartTime, EndTime);
                 DELETE FROM WebIntervals
                 WHERE Id NOT IN (SELECT MIN(Id) FROM WebIntervals GROUP BY Domain, Title, StartTime, EndTime);",
            )?;

            {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO ForegroundIntervals (AppKey, ProcessName, DisplayName, ExePath, StartTime, EndTime, DurationSeconds)
                     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                     WHERE NOT EXISTS (SELECT 1 FROM ForegroundIntervals
                         WHERE AppKey = ?1 AND StartTime = ?5 AND EndTime = ?6)",
                )?;
                let mut seen = HashSet::new();
                for r in &foreground {
                    if !seen.insert((&r.app_key, &r.start_time, &r.end_time)) {
                        continue;
                    }
                    stmt.execute(rusqlite::params![
                        r.app_key,
                        r.process_name,
                        r.display_name,
                        r.exe_path,
                        r.start_time,
                        r.end_time,
                        r.duration_seconds,
                    ])?;
                }
            }
            {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO StateIntervals (State, StartTime, EndTime, DurationSeconds)
                     SELECT ?1, ?2, ?3, ?4
                     WHERE NOT EXISTS (SELECT 1 FROM StateIntervals
                         WHERE State = ?1 AND StartTime = ?2 AND EndTime = ?3)",
                )?;
                let mut seen = HashSet::new();
                for r in &states {
                    if !seen.insert((&r.state, &r.start_time, &r.end_time)) {
                        continue;
                    }
                    stmt.execute(rusqlite::params![
                        r.state,
                        r.start_time,
                        r.end_time,
                        r.duration_seconds,
                    ])?;
                }
            }
            {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO TitleIntervals (AppKey, Title, StartTime, EndTime, DurationSeconds)
                     SELECT ?1, ?2, ?3, ?4, ?5
                     WHERE NOT EXISTS (SELECT 1 FROM TitleIntervals
                         WHERE AppKey = ?1 AND Title = ?2 AND StartTime = ?3 AND EndTime = ?4)",
                )?;
                let mut seen = HashSet::new();
                for r in &titles {
                    if !seen.insert((&r.app_key, &r.title, &r.start_time, &r.end_time)) {
                        continue;
                    }
                    stmt.execute(rusqlite::params![
                        r.app_key,
                        r.title,
                        r.start_time,
                        r.end_time,
                        r.duration_seconds,
                    ])?;
                }
            }
            {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO WebIntervals (Domain, Title, StartTime, EndTime, DurationSeconds)
                     SELECT ?1, ?2, ?3, ?4, ?5
                     WHERE NOT EXISTS (SELECT 1 FROM WebIntervals
                         WHERE Domain = ?1 AND Title = ?2 AND StartTime = ?3 AND EndTime = ?4)",
                )?;
                let mut seen = HashSet::new();
                for r in &web {
                    if !seen.insert((&r.domain, &r.title, &r.start_time, &r.end_time)) {
                        continue;
                    }
                    stmt.execute(rusqlite::params![
                        r.domain,
                        r.title,
                        r.start_time,
                        r.end_time,
                        r.duration_seconds,
                    ])?;
                }
            }
            Ok(())
        })
    }

    pub fn db_stats(&self) -> Result<(i64, i64, i64), rusqlite::Error> {
        let page_size = self.pragma_i64("PRAGMA page_size")?;
        let page_count = self.pragma_i64("PRAGMA page_count")?;
        let freelist = self.pragma_i64("PRAGMA freelist_count")?;
        Ok((page_size, page_count, freelist))
    }

    /// 删除某应用的全部记录（用于剔除统计程序自身的历史行）。
    pub fn delete_app_rows(&self, app_key: &str) -> Result<(), rusqlite::Error> {
        self.in_transaction(|| {
            for sql in [
                "DELETE FROM ForegroundIntervals WHERE AppKey = ?1",
                "DELETE FROM TitleIntervals WHERE AppKey = ?1",
                "DELETE FROM DailyAppUsage WHERE AppKey = ?1",
            ] {
                self.conn.execute(sql, rusqlite::params![app_key])?;
            }
            Ok(())
        })
    }

    /// 保留策略：删除指定日期之前的全部明细（含前台区间与状态区间）与日聚合。
    pub fn purge_before(&self, date: &str) -> Result<(), rusqlite::Error> {
        self.in_transaction(|| {
            for table in [
                "ForegroundIntervals",
                "StateIntervals",
                "TitleIntervals",
                "WebIntervals",
            ] {
                self.conn.execute(
                    &format!("DELETE FROM {table} WHERE substr(StartTime, 1, 10) < ?1"),
                    rusqlite::params![date],
                )?;
            }
            self.conn.execute(
                "DELETE FROM DailyAppUsage WHERE UsageDate < ?1",
                rusqlite::params![date],
            )?;
            Ok(())
        })
    }

    pub fn clear_all(&self) -> Result<(), rusqlite::Error> {
        self.conn.execute_batch(
            "DELETE FROM ForegroundIntervals; DELETE FROM StateIntervals;
             DELETE FROM TitleIntervals; DELETE FROM WebIntervals; DELETE FROM DailyAppUsage;",
        )
    }

    /// 把一组写入包进同一个事务：全成提交，任一失败整批回滚。
    ///
    /// 逐条 execute 会各自隐式提交（WAL 下每条一次 fsync），上万条明细时
    /// store 锁一占就是数十秒，监控线程的 flush 与前端查询全部排队；更麻烦
    /// 的是中途失败会留下半套数据。事务化后耗时降到毫秒级，失败也能安全地
    /// 整批重试。
    fn in_transaction(
        &self,
        f: impl FnOnce() -> Result<(), rusqlite::Error>,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute_batch("BEGIN IMMEDIATE;")?;
        match f() {
            Ok(()) => self.conn.execute_batch("COMMIT;"),
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    /// 恢复备份：清空并写回五张表，全过程包在同一个事务里，失败整体回滚。
    pub fn restore_replace(
        &self,
        daily: &[DailyUsage],
        intervals: &[ForegroundInterval],
        states: &[StateInterval],
        titles: &[TitleInterval],
        web: &[WebInterval],
    ) -> Result<(), rusqlite::Error> {
        self.in_transaction(|| {
            self.clear_all()?;
            self.save_daily_replace(daily)?;
            self.save_intervals(intervals)?;
            self.save_state_intervals(states)?;
            self.save_title_intervals(titles)?;
            self.save_web_intervals(web)
        })
    }

    /// 监控线程一次 flush 的落库入口：五批数据一个事务，全成或全败。
    ///
    /// 调用方在失败时把整批行放回队列重试，所以这里必须全败 ——
    /// save_intervals 是纯 INSERT（没有去重键），只写进去一半再重试就会写出
    /// 重复明细。
    pub fn save_flush(
        &self,
        daily: &[DailyUsage],
        intervals: &[ForegroundInterval],
        states: &[StateInterval],
        titles: &[TitleInterval],
        web: &[WebInterval],
    ) -> Result<(), rusqlite::Error> {
        self.in_transaction(|| {
            self.save_daily_replace(daily)?;
            self.save_intervals(intervals)?;
            self.save_state_intervals(states)?;
            self.save_title_intervals(titles)?;
            self.save_web_intervals(web)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> SqliteStore {
        let path = std::env::temp_dir().join(format!(
            "tracker_test_{}_{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&path);
        SqliteStore::open(path.to_string_lossy().as_ref()).unwrap()
    }

    #[test]
    fn 存取与日期过滤() {
        let store = temp_db();
        let daily = vec![DailyUsage {
            usage_date: "2026-11-04".into(),
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            active_seconds: 60.0,
        }];
        store.save_daily_replace(&daily).unwrap();
        let rows = store.query_daily("2026-11-04", "2026-11-04").unwrap();
        assert_eq!(rows.len(), 1);
        assert!(
            store
                .query_daily("2026-11-05", "2026-11-05")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn 绝对覆盖幂等() {
        let store = temp_db();
        let row = DailyUsage {
            usage_date: "2026-11-04".into(),
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            active_seconds: 30.0,
        };
        store
            .save_daily_replace(std::slice::from_ref(&row))
            .unwrap();
        let mut grown = row.clone();
        grown.active_seconds = 90.0;
        store.save_daily_replace(&[grown]).unwrap();
        let rows = store.query_daily("2026-11-04", "2026-11-04").unwrap();
        assert_eq!(rows[0].active_seconds, 90.0, "重复 flush 不应累加");
    }

    #[test]
    fn 恢复备份抹掉旧行并写回五张表() {
        let store = temp_db();
        // 先塞一份"旧数据"，恢复后应当彻底消失（而不是和备份混在一起）
        store
            .save_daily_replace(&[DailyUsage {
                usage_date: "2026-01-01".into(),
                app_key: "old".into(),
                process_name: "old".into(),
                display_name: "OLD".into(),
                exe_path: "old.exe".into(),
                active_seconds: 1.0,
            }])
            .unwrap();
        store
            .save_title_intervals(&[TitleInterval {
                app_key: "old".into(),
                title: "旧标题".into(),
                start_time: "2026-01-01 10:00:00.000".into(),
                end_time: "2026-01-01 10:00:10.000".into(),
                duration_seconds: 10.0,
            }])
            .unwrap();

        let daily = vec![DailyUsage {
            usage_date: "2026-11-15".into(),
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            active_seconds: 120.0,
        }];
        let intervals = vec![ForegroundInterval {
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            start_time: "2026-11-15 09:00:00.000".into(),
            end_time: "2026-11-15 09:02:00.000".into(),
            duration_seconds: 120.0,
        }];
        let states = vec![StateInterval {
            state: "Active".into(),
            start_time: "2026-11-15 09:00:00.000".into(),
            end_time: "2026-11-15 09:02:00.000".into(),
            duration_seconds: 120.0,
        }];
        let titles = vec![TitleInterval {
            app_key: "a".into(),
            title: "新标题".into(),
            start_time: "2026-11-15 09:00:00.000".into(),
            end_time: "2026-11-15 09:02:00.000".into(),
            duration_seconds: 120.0,
        }];
        let web = vec![WebInterval {
            domain: "example.com".into(),
            title: "示例".into(),
            start_time: "2026-11-15 09:00:00.000".into(),
            end_time: "2026-11-15 09:02:00.000".into(),
            duration_seconds: 120.0,
        }];

        store
            .restore_replace(&daily, &intervals, &states, &titles, &web)
            .unwrap();

        let all_daily = store.query_daily("0000-01-01", "9999-12-31").unwrap();
        assert_eq!(all_daily.len(), 1, "旧日聚合应被清空");
        assert_eq!(all_daily[0].usage_date, "2026-11-15");
        assert_eq!(
            store
                .query_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .query_state_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );
        let all_titles = store
            .query_title_intervals("0000-01-01", "9999-12-31")
            .unwrap();
        assert_eq!(all_titles.len(), 1, "旧标题应被清空");
        assert_eq!(all_titles[0].title, "新标题");
        assert_eq!(
            store
                .query_web_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn 状态区间存取与保留清理() {
        let store = temp_db();
        let states = vec![
            StateInterval {
                state: "Idle".into(),
                start_time: "2026-11-03 10:00:00.000".into(),
                end_time: "2026-11-03 10:05:00.000".into(),
                duration_seconds: 300.0,
            },
            StateInterval {
                state: "Locked".into(),
                start_time: "2026-11-04 09:00:00.000".into(),
                end_time: "2026-11-04 09:10:00.000".into(),
                duration_seconds: 600.0,
            },
        ];
        store.save_state_intervals(&states).unwrap();
        assert_eq!(
            store
                .query_state_intervals("2026-11-04", "2026-11-04")
                .unwrap()
                .len(),
            1
        );

        store.purge_before("2026-11-04").unwrap();
        assert!(
            store
                .query_state_intervals("2026-11-03", "2026-11-03")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .query_state_intervals("2026-11-04", "2026-11-04")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn checkpoint_不报错且不丢数据() {
        let store = temp_db();
        // 写一点东西，让 WAL 里确实有脏页
        store
            .save_daily_replace(&[DailyUsage {
                usage_date: "2026-11-16".into(),
                app_key: "a".into(),
                process_name: "a".into(),
                display_name: "A".into(),
                exe_path: "a.exe".into(),
                active_seconds: 42.0,
            }])
            .unwrap();
        // busy 标志在单连接、无并发读的环境下应为 0；后面两个数字与帧数相关，
        // 这里只断言不 panic 且数据仍在，避免把 SQLite 内部计数当契约。
        let (busy, _, _) = store.checkpoint().unwrap();
        assert_eq!(busy, 0, "无并发读者时 checkpoint 不应 busy");
        let rows = store.query_daily("2026-11-16", "2026-11-16").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].active_seconds, 42.0);
    }

    #[test]
    fn 打开后_wal_上限已配置() {
        let store = temp_db();
        assert_eq!(store.pragma_i64("PRAGMA wal_autocheckpoint").unwrap(), 1000);
        assert_eq!(
            store.pragma_i64("PRAGMA journal_size_limit").unwrap(),
            1048576,
            "journal_size_limit 决定 checkpoint 后 -wal 能被截到多小"
        );
    }

    #[test]
    fn db_stats_页大小与页数自洽() {
        let store = temp_db();
        let (page_size, page_count, freelist) = store.db_stats().unwrap();
        assert_eq!(page_size, 4096, "建库默认页大小");
        assert!(page_count > 0);
        assert!(freelist >= 0 && freelist <= page_count);
    }

    #[test]
    fn 落库失败整批回滚且重试不重复() {
        let store = temp_db();
        let intervals = vec![ForegroundInterval {
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            start_time: "2026-11-15 09:00:00.000".into(),
            end_time: "2026-11-15 09:02:00.000".into(),
            duration_seconds: 120.0,
        }];
        // 只读连接模拟磁盘写满 / 库被外部占用：这一批必须整体失败
        store.conn.execute_batch("PRAGMA query_only = ON;").unwrap();
        assert!(store.save_flush(&[], &intervals, &[], &[], &[]).is_err());
        store
            .conn
            .execute_batch("PRAGMA query_only = OFF;")
            .unwrap();
        assert!(
            store
                .query_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .is_empty(),
            "失败的事务不能留下半套数据"
        );
        // 同一批行重试成功，且只写进去一次（save_intervals 没有去重键）
        store.save_flush(&[], &intervals, &[], &[], &[]).unwrap();
        assert_eq!(
            store
                .query_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1,
            "重试不能写出重复明细"
        );
    }

    #[test]
    fn delete_app_rows_带引号的键被当作参数而非_sql() {
        let store = temp_db();
        let evil = "x'; DROP TABLE DailyAppUsage; --";
        store
            .save_daily(&[daily_row("2026-11-20", evil, 10.0)])
            .unwrap();
        store
            .save_daily(&[daily_row("2026-11-20", "safe", 20.0)])
            .unwrap();
        store.delete_app_rows(evil).unwrap();
        let rows = store.query_daily("2026-11-20", "2026-11-20").unwrap();
        assert_eq!(rows.len(), 1, "只应删掉参数匹配的那一行");
        assert_eq!(rows[0].app_key, "safe");
    }

    #[test]
    fn purge_before_带引号的日期被当作参数而非_sql() {
        let store = temp_db();
        let evil = "2026-11-20'; DROP TABLE DailyAppUsage; --";
        store
            .save_daily(&[
                daily_row("2026-11-10", "safe", 10.0),
                daily_row("2026-11-25", "safe", 20.0),
            ])
            .unwrap();
        store.purge_before(evil).unwrap();
        let rows = store.query_daily("0000-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 1, "只应保留日期不小于参数的行");
        assert_eq!(rows[0].usage_date, "2026-11-25");
    }

    fn daily_row(date: &str, key: &str, secs: f64) -> DailyUsage {
        DailyUsage {
            usage_date: date.into(),
            app_key: key.into(),
            process_name: key.into(),
            display_name: key.to_uppercase(),
            exe_path: format!("{key}.exe"),
            active_seconds: secs,
        }
    }

    fn foreground_row(key: &str, start: &str, secs: f64) -> ForegroundInterval {
        ForegroundInterval {
            app_key: key.into(),
            process_name: key.into(),
            display_name: key.to_uppercase(),
            exe_path: format!("{key}.exe"),
            start_time: start.into(),
            end_time: format!("{start}_end"),
            duration_seconds: secs,
        }
    }

    #[test]
    fn 合并目录五表无丢失且日聚合不翻倍() {
        let a = temp_db();
        let b = temp_db();
        a.save_daily_replace(&[daily_row("2026-11-01", "a", 60.0)])
            .unwrap();
        a.save_intervals(&[foreground_row("a", "2026-11-01 09:00", 60.0)])
            .unwrap();
        a.save_state_intervals(&[StateInterval {
            state: "Active".into(),
            start_time: "2026-11-01 09:00".into(),
            end_time: "2026-11-01 09:01".into(),
            duration_seconds: 60.0,
        }])
        .unwrap();
        a.save_title_intervals(&[TitleInterval {
            app_key: "a".into(),
            title: "标题A".into(),
            start_time: "2026-11-01 09:00".into(),
            end_time: "2026-11-01 09:01".into(),
            duration_seconds: 60.0,
        }])
        .unwrap();
        a.save_web_intervals(&[WebInterval {
            domain: "example.com".into(),
            title: "示例A".into(),
            start_time: "2026-11-01 09:00".into(),
            end_time: "2026-11-01 09:01".into(),
            duration_seconds: 60.0,
        }])
        .unwrap();

        b.save_daily_replace(&[
            daily_row("2026-11-01", "a", 30.0),
            daily_row("2026-11-02", "b", 20.0),
        ])
        .unwrap();
        b.save_intervals(&[foreground_row("b", "2026-11-02 10:00", 20.0)])
            .unwrap();

        b.merge_from(&a).unwrap();
        let daily = b.query_daily("0000-01-01", "9999-12-31").unwrap();
        assert_eq!(daily.len(), 2);
        assert_eq!(
            daily
                .iter()
                .find(|r| r.usage_date == "2026-11-01")
                .unwrap()
                .active_seconds,
            60.0,
            "同一日聚合取两库较大值，不累加"
        );
        assert_eq!(
            b.query_intervals("0000-01-01", "9999-12-31").unwrap().len(),
            2
        );
        assert_eq!(
            b.query_state_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            b.query_title_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            b.query_web_intervals("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            1
        );

        // 幂等：重复合并同一源库不应新增任何行
        b.merge_from(&a).unwrap();
        assert_eq!(b.query_daily("0000-01-01", "9999-12-31").unwrap().len(), 2);
        assert_eq!(
            b.query_intervals("0000-01-01", "9999-12-31").unwrap().len(),
            2
        );

        // 反向合并与来回切换：两库最终一致且无重复
        a.merge_from(&b).unwrap();
        b.merge_from(&a).unwrap();
        assert_eq!(a.query_daily("0000-01-01", "9999-12-31").unwrap().len(), 2);
        assert_eq!(b.query_daily("0000-01-01", "9999-12-31").unwrap().len(), 2);
        assert_eq!(
            a.query_intervals("0000-01-01", "9999-12-31").unwrap().len(),
            2
        );
        assert_eq!(
            b.query_intervals("0000-01-01", "9999-12-31").unwrap().len(),
            2
        );
    }

    #[test]
    fn 合并明细按自然键去重且目标优先() {
        let a = temp_db();
        let b = temp_db();
        // 目标库已有重复行（历史纯 INSERT 留下），以及与目标同键但时长不同的源行
        b.save_intervals(&[
            foreground_row("a", "2026-11-01 09:00", 11.0),
            foreground_row("a", "2026-11-01 09:00", 12.0),
        ])
        .unwrap();
        let mut differing = foreground_row("a", "2026-11-01 09:00", 99.0);
        differing.display_name = "源库名称".into();
        a.save_intervals(&[
            differing,
            foreground_row("b", "2026-11-01 10:00", 30.0),
            // 畸形 StartTime 不能被日期过滤静默跳过
            foreground_row("c", "bad-timestamp", 5.0),
        ])
        .unwrap();

        b.merge_from(&a).unwrap();
        let rows = b.query_intervals("0000-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 2, "日期区间查询只返回正常时间戳行");
        let same = rows
            .iter()
            .find(|r| r.start_time == "2026-11-01 09:00")
            .unwrap();
        assert_eq!(
            same.duration_seconds, 11.0,
            "同事件键目标库行优先，且收敛重复行保留最小 Id"
        );
        assert_eq!(same.display_name, "A");
        let total: i64 = b
            .conn
            .query_row("SELECT COUNT(*) FROM ForegroundIntervals", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(total, 3, "合并本身不按日期过滤，畸形 StartTime 也要并入");
        // 收敛后保留的最小 Id 应仍对应第一条目标行
        let min_id: i64 = b
            .conn
            .query_row(
                "SELECT MIN(Id) FROM ForegroundIntervals WHERE AppKey = 'a'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let kept: f64 = b
            .conn
            .query_row(
                "SELECT DurationSeconds FROM ForegroundIntervals WHERE Id = ?1",
                [min_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 11.0);
    }

    #[test]
    fn 合并失败整批回滚() {
        let a = temp_db();
        let b = temp_db();
        a.save_daily_replace(&[daily_row("2026-11-01", "a", 60.0)])
            .unwrap();
        b.save_daily_replace(&[daily_row("2026-11-01", "a", 10.0)])
            .unwrap();
        b.conn.execute_batch("PRAGMA query_only = ON;").unwrap();
        assert!(b.merge_from(&a).is_err());
        b.conn.execute_batch("PRAGMA query_only = OFF;").unwrap();
        let rows = b.query_daily("0000-01-01", "9999-12-31").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].active_seconds, 10.0, "失败事务不能改动目标库");
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "tracker_quarantine_{}_{}_{}",
            std::process::id(),
            name,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn 损坏数据库改名留档后能重建并写入() {
        let path = temp_path("garbage");
        let text = path.to_string_lossy().to_string();
        std::fs::write(&path, "not a sqlite database").unwrap();
        assert!(SqliteStore::open(&text).is_err(), "垃圾内容必须打不开");

        let dest = quarantine_db(&text, "TEST").unwrap();
        assert_eq!(
            std::fs::read_to_string(&dest).unwrap(),
            "not a sqlite database",
            "坏库原文必须留档"
        );
        assert!(!path.exists(), "主库应该已经让出路径");

        let fresh = SqliteStore::open(&text).expect("改名后必须能建新库");
        let row = DailyUsage {
            usage_date: "2026-11-29".into(),
            app_key: "a".into(),
            process_name: "a".into(),
            display_name: "A".into(),
            exe_path: "a.exe".into(),
            active_seconds: 12.0,
        };
        fresh
            .save_daily_replace(std::slice::from_ref(&row))
            .unwrap();
        assert_eq!(
            fresh.query_daily("2026-11-29", "2026-11-29").unwrap().len(),
            1
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&dest).ok();
    }

    #[test]
    fn 损坏数据库的_wal_与_shm_一起留档() {
        let path = temp_path("sidecars");
        let text = path.to_string_lossy().to_string();
        std::fs::write(&path, "not a sqlite database").unwrap();
        std::fs::write(format!("{text}-wal"), "wal").unwrap();
        std::fs::write(format!("{text}-shm"), "shm").unwrap();

        let dest = quarantine_db(&text, "TEST").unwrap();
        assert!(dest.exists());
        assert!(!std::path::PathBuf::from(format!("{text}-wal")).exists());
        assert!(!std::path::PathBuf::from(format!("{text}-shm")).exists());
        assert!(std::path::PathBuf::from(format!("{text}-wal.corrupt-TEST")).exists());
        assert!(std::path::PathBuf::from(format!("{text}-shm.corrupt-TEST")).exists());
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&dest).ok();
        std::fs::remove_file(format!("{text}-wal.corrupt-TEST")).ok();
        std::fs::remove_file(format!("{text}-shm.corrupt-TEST")).ok();
    }

    #[test]
    fn 留档目标被占用时明确报错() {
        let path = temp_path("blocked");
        let text = path.to_string_lossy().to_string();
        std::fs::write(&path, "not a sqlite database").unwrap();
        let dest = format!("{text}.corrupt-TEST");
        std::fs::create_dir(&dest).unwrap();

        assert!(quarantine_db(&text, "TEST").is_err());
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("not a sqlite")
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_dir(&dest).ok();
    }

    #[test]
    fn 损坏的_wal_导致打开失败且隔离后不背旧页() {
        let path = temp_path("bad-wal");
        let text = path.to_string_lossy().to_string();
        std::fs::write(&path, "not a sqlite database").unwrap();
        std::fs::write(format!("{text}-wal"), "garbage-wal-header").unwrap();
        assert!(SqliteStore::open(&text).is_err(), "损坏的 WAL 不能静默忽略");

        let dest = quarantine_db(&text, "TEST").unwrap();
        assert!(dest.exists());
        assert!(
            !std::path::PathBuf::from(format!("{text}-wal")).exists(),
            "隔离后不得留下损坏的 WAL 旁文件"
        );
        let fresh = SqliteStore::open(&text).expect("隔离后必须能建新库");
        assert!(
            fresh
                .query_daily("0000-01-01", "9999-12-31")
                .unwrap()
                .is_empty(),
            "新库不得背回损坏 WAL 的旧页"
        );
        fresh
            .save_daily_replace(std::slice::from_ref(&daily_row("2026-12-01", "fresh", 5.0)))
            .unwrap();
        assert_eq!(
            fresh.query_daily("2026-12-01", "2026-12-01").unwrap().len(),
            1
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&dest).ok();
        std::fs::remove_file(format!("{text}-wal.corrupt-TEST")).ok();
    }

    #[test]
    fn checkpoint_后_wal_文件被截断到上限内() {
        let path = temp_path("wal-limit");
        let text = path.to_string_lossy().to_string();
        {
            let store = SqliteStore::open(&text).unwrap();
            let rows: Vec<DailyUsage> = (0..300)
                .map(|i| {
                    daily_row(
                        &format!("2026-12-{:02}", i % 28 + 1),
                        &format!("app{i}"),
                        60.0,
                    )
                })
                .collect();
            store.save_daily_replace(&rows).unwrap();
            let (busy, _, _) = store.checkpoint().unwrap();
            assert_eq!(busy, 0);
        }
        let wal_len = std::fs::metadata(format!("{text}-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
        assert!(
            wal_len <= 1048576,
            "checkpoint 后 -wal 应截断到 1 MiB 内: {wal_len}"
        );
        let reopened = SqliteStore::open(&text).unwrap();
        assert_eq!(
            reopened
                .query_daily("0000-01-01", "9999-12-31")
                .unwrap()
                .len(),
            300
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(format!("{text}-wal")).ok();
        std::fs::remove_file(format!("{text}-shm")).ok();
    }

    #[test]
    fn 双连接_wal_读写与检查点一致() {
        let path = temp_path("wal-concurrent");
        let text = path.to_string_lossy().to_string();
        let a = SqliteStore::open(&text).unwrap();
        let b = SqliteStore::open(&text).unwrap();

        a.save_daily_replace(std::slice::from_ref(&daily_row("2026-12-01", "a", 10.0)))
            .unwrap();
        let (busy, _, _) = a.checkpoint().unwrap();
        assert_eq!(busy, 0, "无活跃事务时另一连接不应阻塞 checkpoint");
        assert_eq!(b.query_daily("2026-12-01", "2026-12-01").unwrap().len(), 1);

        b.save_daily_replace(std::slice::from_ref(&daily_row("2026-12-02", "b", 20.0)))
            .unwrap();
        assert_eq!(a.query_daily("2026-12-02", "2026-12-02").unwrap().len(), 1);
        drop(a);
        drop(b);
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(format!("{text}-wal")).ok();
        std::fs::remove_file(format!("{text}-shm")).ok();
    }

    #[test]
    fn 事务中途注入错误整批回滚且重启后不残留() {
        let path = temp_path("wal-rollback");
        let text = path.to_string_lossy().to_string();
        {
            let store = SqliteStore::open(&text).unwrap();
            let failed = store.in_transaction(|| {
                store.conn.execute(
                    "INSERT INTO DailyAppUsage
                         (UsageDate, AppKey, ProcessName, DisplayName, ExePath, ActiveSeconds)
                         VALUES ('2026-12-03', 'half', 'half', 'Half', 'half.exe', 1.0)",
                    [],
                )?;
                Err(rusqlite::Error::InvalidQuery)
            });
            assert!(failed.is_err());
            assert!(
                store
                    .query_daily("2026-12-03", "2026-12-03")
                    .unwrap()
                    .is_empty(),
                "事务中途失败不得留下半条"
            );
        }
        let reopened = SqliteStore::open(&text).unwrap();
        assert!(
            reopened
                .query_daily("2026-12-03", "2026-12-03")
                .unwrap()
                .is_empty(),
            "重启后 WAL 也不得回放半条"
        );
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(format!("{text}-wal")).ok();
        std::fs::remove_file(format!("{text}-shm")).ok();
    }
}
