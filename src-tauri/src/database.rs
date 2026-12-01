use crate::{CommandError, ProbeStatus, Sample};
use rusqlite::{backup::Backup, params, Connection, DatabaseName, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    error::Error,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const SCHEMA_VERSION: i32 = 2;
const HISTORY_LIMIT: usize = 10_000;
/// 整体曲线最多返回的桶数；桶宽从下面的「整」间隔里挑。
const MAX_BUCKETS: usize = 160;
const NICE_BUCKETS: [i64; 10] = [
    1_000,
    5_000,
    10_000,
    30_000,
    60_000,
    300_000,
    900_000,
    3_600_000,
    21_600_000,
    86_400_000,
];
type DatabaseResult<T> = Result<T, Box<dyn Error>>;

/// 结果组：一次保存的运行，结束时按结束时间命名。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunRecord {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) started_at: i64,
    pub(crate) ended_at: Option<i64>,
    pub(crate) interval_ms: u64,
    pub(crate) timeout_ms: u32,
    pub(crate) packets: u64,
    /// 该组样本里实际出现的目标数；增删目标后随样本变化。
    pub(crate) target_count: usize,
    pub(crate) sample_count: usize,
}

/// 一次记录的整体数据：元信息 + 每个目标在整个记录上的统计与曲线桶点。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunDetail {
    pub(crate) run: RunRecord,
    pub(crate) stats: HashMap<String, WindowStats>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowSummary {
    pub(crate) count: usize,
    pub(crate) replies: usize,
    pub(crate) lost: usize,
    pub(crate) average: Option<f64>,
    pub(crate) minimum: Option<f64>,
    pub(crate) maximum: Option<f64>,
    pub(crate) p95: Option<f64>,
    pub(crate) jitter: Option<f64>,
    pub(crate) last: Option<Sample>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrendPoint {
    pub(crate) ts: i64,
    pub(crate) average: Option<f64>,
    pub(crate) minimum: Option<f64>,
    pub(crate) maximum: Option<f64>,
    pub(crate) count: usize,
    pub(crate) lost: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowStats {
    pub(crate) summary: WindowSummary,
    pub(crate) points: Vec<TrendPoint>,
}

#[derive(Default)]
struct BucketAccum {
    replies: usize,
    lost: usize,
    total: f64,
    minimum: Option<f64>,
    maximum: Option<f64>,
}

pub(crate) struct Database {
    path: PathBuf,
    connection: Mutex<Connection>,
}

impl Database {
    pub(crate) fn open(path: PathBuf) -> Result<Self, CommandError> {
        let connection = open_connection(&path).map_err(|error| database_error(&path, error))?;
        Ok(Self {
            path,
            connection: Mutex::new(connection),
        })
    }

    pub(crate) fn load_config(&self) -> Result<String, CommandError> {
        let value = self
            .lock()
            .query_row("SELECT value FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|error| database_error(&self.path, error))?;
        Ok(value.unwrap_or_default())
    }

    pub(crate) fn save_config(&self, value: &str) -> Result<(), CommandError> {
        self.lock()
            .execute(
                "INSERT INTO settings(id, value) VALUES(1, ?1)
                 ON CONFLICT(id) DO UPDATE SET value = excluded.value",
                [value],
            )
            .map_err(|error| database_error(&self.path, error))?;
        Ok(())
    }

    pub(crate) fn history(&self, id: &str, since: i64) -> Result<Vec<Sample>, CommandError> {
        let connection = self.lock();
        read_history(&connection, id, since).map_err(|error| database_error(&self.path, error))
    }

    /// 一次锁库读出多个目标的历史，避免逐个目标跨线程往返。
    pub(crate) fn histories(
        &self,
        ids: &[String],
        since: i64,
    ) -> Result<HashMap<String, Vec<Sample>>, CommandError> {
        let connection = self.lock();
        let mut histories = HashMap::with_capacity(ids.len());
        for id in ids {
            let samples = read_history(&connection, id, since)
                .map_err(|error| database_error(&self.path, error))?;
            histories.insert(id.clone(), samples);
        }
        Ok(histories)
    }

    pub(crate) fn store_sample(
        &self,
        id: &str,
        sample: &Sample,
        run: Option<i64>,
    ) -> Result<(), CommandError> {
        self.lock()
            .execute(
                "INSERT INTO samples(host, ts, ms, status, run) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![id, sample.ts, sample.ms, sample.status.as_str(), run],
            )
            .map_err(|error| database_error(&self.path, error))?;
        Ok(())
    }

    /// 新建一条结果组，返回自增 id。
    pub(crate) fn create_run(
        &self,
        name: &str,
        started_at: i64,
        interval_ms: u64,
        timeout_ms: u32,
        packets: u64,
        target_count: usize,
    ) -> Result<i64, CommandError> {
        let connection = self.lock();
        connection
            .execute(
                "INSERT INTO runs(name, started_at, interval_ms, timeout_ms, packets, target_count)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![name, started_at, interval_ms, timeout_ms, packets, target_count],
            )
            .map_err(|error| database_error(&self.path, error))?;
        Ok(connection.last_insert_rowid())
    }

    /// 结束结果组：只在第一次结束时写入结束时间；名称为空时用前端给的本地时间兜底。
    pub(crate) fn finish_run(
        &self,
        id: i64,
        ended_at: i64,
        fallback_name: &str,
    ) -> Result<Option<RunRecord>, CommandError> {
        let connection = self.lock();
        connection
            .execute(
                "UPDATE runs SET ended_at = COALESCE(ended_at, ?2),
                        name = CASE WHEN name = '' THEN ?3 ELSE name END
                 WHERE id = ?1",
                params![id, ended_at, fallback_name],
            )
            .map_err(|error| database_error(&self.path, error))?;
        read_run(&connection, id).map_err(|error| database_error(&self.path, error))
    }

    /// 继续一个结果组：清空结束时间，保留名称，记录本次的间隔/超时/包数。
    pub(crate) fn resume_run(
        &self,
        id: i64,
        interval_ms: u64,
        timeout_ms: u32,
        packets: u64,
    ) -> Result<Option<RunRecord>, CommandError> {
        let connection = self.lock();
        connection
            .execute(
                "UPDATE runs SET ended_at = NULL, interval_ms = ?2, timeout_ms = ?3, packets = ?4
                 WHERE id = ?1",
                params![id, interval_ms, timeout_ms, packets],
            )
            .map_err(|error| database_error(&self.path, error))?;
        read_run(&connection, id).map_err(|error| database_error(&self.path, error))
    }

    pub(crate) fn rename_run(
        &self,
        id: i64,
        name: &str,
    ) -> Result<Option<RunRecord>, CommandError> {
        let connection = self.lock();
        connection
            .execute(
                "UPDATE runs SET name = ?2 WHERE id = ?1",
                params![id, name],
            )
            .map_err(|error| database_error(&self.path, error))?;
        read_run(&connection, id).map_err(|error| database_error(&self.path, error))
    }

    /// 该结果组包含的目标 id（按样本去重）；继续监测前用来锁定目标范围。
    pub(crate) fn run_targets(&self, run: i64) -> Result<Vec<String>, CommandError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT DISTINCT host FROM samples WHERE run = ?1 ORDER BY host")
            .map_err(|error| database_error(&self.path, error))?;
        let rows = statement
            .query_map([run], |row| row.get::<_, String>(0))
            .map_err(|error| database_error(&self.path, error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| database_error(&self.path, error))
    }

    /// 只清掉某个目标在这个结果组里的样本，其他结果与实时历史不受影响。
    pub(crate) fn reset_run_samples(&self, host: &str, run: i64) -> Result<usize, CommandError> {
        let connection = self.lock();
        let deleted = connection
            .execute(
                "DELETE FROM samples WHERE host = ?1 AND run = ?2",
                params![host, run],
            )
            .map_err(|error| database_error(&self.path, error))?;
        reclaim_space(&connection);
        Ok(deleted)
    }

    /// 继续监测时把该组最近 10,000 条样本填回表格。
    pub(crate) fn run_histories(
        &self,
        run: i64,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<Sample>>, CommandError> {
        let connection = self.lock();
        let mut histories = HashMap::with_capacity(ids.len());
        for id in ids {
            let mut statement = connection
                .prepare(
                    "SELECT ts, ms, status FROM samples
                     WHERE host = ?1 AND run = ?2 ORDER BY ts DESC, rowid DESC LIMIT ?3",
                )
                .map_err(|error| database_error(&self.path, error))?;
            let rows = statement
                .query_map(params![id, run, HISTORY_LIMIT], sample_row)
                .map_err(|error| database_error(&self.path, error))?;
            let mut samples = rows
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| database_error(&self.path, error))?;
            samples.reverse();
            histories.insert(id.clone(), samples);
        }
        Ok(histories)
    }

    pub(crate) fn list_runs(&self) -> Result<Vec<RunRecord>, CommandError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare(
                "SELECT r.id, r.name, r.started_at, r.ended_at, r.interval_ms, r.timeout_ms,
                        r.packets,
                        (SELECT COUNT(DISTINCT host) FROM samples s WHERE s.run = r.id),
                        (SELECT COUNT(*) FROM samples s WHERE s.run = r.id)
                 FROM runs r
                 ORDER BY (r.ended_at IS NULL) DESC,
                          COALESCE(r.ended_at, r.started_at) DESC, r.id DESC",
            )
            .map_err(|error| database_error(&self.path, error))?;
        let rows = statement
            .query_map([], run_row)
            .map_err(|error| database_error(&self.path, error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| database_error(&self.path, error))
    }

    /// 每个结果组里当前被取消勾选的目标数。只用于列表标注，样本本身仍保留。
    pub(crate) fn unchecked_target_counts(
        &self,
        inactive: &[String],
    ) -> Result<HashMap<i64, usize>, CommandError> {
        if inactive.is_empty() {
            return Ok(HashMap::new());
        }
        let connection = self.lock();
        let placeholders = vec!["?"; inactive.len()].join(",");
        let sql = format!(
            "SELECT run, COUNT(DISTINCT host) FROM samples
             WHERE run IS NOT NULL AND host IN ({placeholders})
             GROUP BY run"
        );
        let mut statement = connection
            .prepare(&sql)
            .map_err(|error| database_error(&self.path, error))?;
        let rows = statement
            .query_map(rusqlite::params_from_iter(inactive.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as usize))
            })
            .map_err(|error| database_error(&self.path, error))?;
        let mut counts = HashMap::new();
        for row in rows {
            let (run, count) = row.map_err(|error| database_error(&self.path, error))?;
            counts.insert(run, count);
        }
        Ok(counts)
    }

    pub(crate) fn get_run(&self, id: i64) -> Result<Option<RunRecord>, CommandError> {
        let connection = self.lock();
        read_run(&connection, id).map_err(|error| database_error(&self.path, error))
    }

    /// 删除记录及其全部样本，返回删除的样本数。
    pub(crate) fn delete_run(&self, id: i64) -> Result<usize, CommandError> {
        let connection = self.lock();
        let deleted = connection
            .execute("DELETE FROM samples WHERE run = ?1", [id])
            .map_err(|error| database_error(&self.path, error))?;
        connection
            .execute("DELETE FROM runs WHERE id = ?1", [id])
            .map_err(|error| database_error(&self.path, error))?;
        reclaim_space(&connection);
        Ok(deleted)
    }

    /// 导出用：读取某个记录下该目标的全部样本，不套 10,000 条上限。
    pub(crate) fn run_samples(&self, id: &str, run: i64) -> Result<Vec<Sample>, CommandError> {
        let connection = self.lock();
        read_run_samples(&connection, id, run)
            .map_err(|error| database_error(&self.path, error))
    }

    /// 实时视图/当前结果组的整体曲线：按目标与时间窗（可选只算某个结果组）流式聚合。
    pub(crate) fn window_stats(
        &self,
        id: &str,
        since: i64,
        until: i64,
        run: Option<i64>,
        bucket: Option<i64>,
    ) -> Result<WindowStats, CommandError> {
        let connection = self.lock();
        let until = until.max(since + 1);
        let result = match run {
            Some(run) => {
                let mut statement = connection
                    .prepare(
                        "SELECT ts, ms, status FROM samples
                         WHERE host = ?1 AND run = ?2 AND ts >= ?3 AND ts < ?4
                         ORDER BY ts, rowid",
                    )
                    .map_err(|error| database_error(&self.path, error))?;
                let rows = statement
                    .query_map(params![id, run, since, until], sample_row)
                    .map_err(|error| database_error(&self.path, error))?;
                compute_stats(rows, since, until, bucket)
            }
            None => {
                let mut statement = connection
                    .prepare(
                        "SELECT ts, ms, status FROM samples
                         WHERE host = ?1 AND ts >= ?2 AND ts < ?3 ORDER BY ts, rowid",
                    )
                    .map_err(|error| database_error(&self.path, error))?;
                let rows = statement
                    .query_map(params![id, since, until], sample_row)
                    .map_err(|error| database_error(&self.path, error))?;
                compute_stats(rows, since, until, bucket)
            }
        };
        result.map_err(|error| database_error(&self.path, error))
    }

    /// 该结果组的整体统计，按目标分别聚合。
    pub(crate) fn run_stats(&self, id: i64) -> Result<RunDetail, CommandError> {
        let connection = self.lock();
        let run = read_run(&connection, id)
            .map_err(|error| database_error(&self.path, error))?
            .ok_or_else(|| CommandError::new("database", "结果组不存在或已被删除"))?;
        let until = run.ended_at.unwrap_or_else(now_ms).max(run.started_at + 1);
        let mut hosts_statement = connection
            .prepare("SELECT DISTINCT host FROM samples WHERE run = ?1")
            .map_err(|error| database_error(&self.path, error))?;
        let hosts = hosts_statement
            .query_map([id], |row| row.get::<_, String>(0))
            .map_err(|error| database_error(&self.path, error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| database_error(&self.path, error))?;
        let mut stats = HashMap::with_capacity(hosts.len());
        for host in hosts {
            let mut statement = connection
                .prepare(
                    "SELECT ts, ms, status FROM samples
                     WHERE host = ?1 AND run = ?2 ORDER BY ts, rowid",
                )
                .map_err(|error| database_error(&self.path, error))?;
            let rows = statement
                .query_map(params![host, id], sample_row)
                .map_err(|error| database_error(&self.path, error))?;
            let window = compute_stats(rows, run.started_at, until, None)
                .map_err(|error| database_error(&self.path, error))?;
            stats.insert(host, window);
        }
        Ok(RunDetail { run, stats })
    }

    /// 删除某个目标的全部样本，返回删除行数。
    /// 删除目标后它的历史没有再读的可能，留着只会让库无限增长；
    /// 行内「重置样本」也走这里，清空后重新累积。
    pub(crate) fn forget_samples(&self, id: &str) -> Result<usize, CommandError> {
        if id.is_empty() {
            return Ok(0);
        }
        let connection = self.lock();
        let deleted = delete_samples(&connection, id).map_err(|error| database_error(&self.path, error))?;
        reclaim_space(&connection);
        Ok(deleted)
    }

    /// 清理孤儿样本：目标已不在配置里，这些历史再也没有入口可读。
    /// 用「保留列表」而不是布尔标记，避免启动时误删仍在配置中的目标。
    pub(crate) fn prune_orphan_samples(&self, keep: &[String]) -> Result<usize, CommandError> {
        let connection = self.lock();
        let deleted = delete_orphan_samples(&connection, keep)
            .map_err(|error| database_error(&self.path, error))?;
        reclaim_space(&connection);
        Ok(deleted)
    }

    /// 删除指定目标早于 `cutoff` 的样本。
    /// 按目标逐条删除可以走 `(host, ts)` 索引，避免整表扫描和长时间写锁。
    pub(crate) fn prune_before(&self, ids: &[String], cutoff: i64) -> Result<usize, CommandError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let connection = self.lock();
        let deleted = delete_samples_before(&connection, ids, cutoff)
            .map_err(|error| database_error(&self.path, error))?;
        reclaim_space(&connection);
        Ok(deleted)
    }

    /// 退出前把 WAL 刷回主库并截断，减少异常残留。
    pub(crate) fn checkpoint_wal(&self) -> Result<(), CommandError> {
        let connection = self.lock();
        connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|error| database_error(&self.path, error))?;
        Ok(())
    }

    /// 持锁期间 panic 会把互斥量标记为中毒；这里继续使用内部连接，
    /// 避免一次偶发 panic 让整个会话都无法读写数据库。
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn delete_samples(connection: &Connection, id: &str) -> rusqlite::Result<usize> {
    connection.execute("DELETE FROM samples WHERE host = ?1", params![id])
}

fn delete_orphan_samples(connection: &Connection, keep: &[String]) -> rusqlite::Result<usize> {
    if keep.is_empty() {
        return connection.execute("DELETE FROM samples", []);
    }
    let placeholders = vec!["?"; keep.len()].join(",");
    let sql = format!("DELETE FROM samples WHERE host NOT IN ({placeholders})");
    let mut statement = connection.prepare(&sql)?;
    statement.execute(rusqlite::params_from_iter(keep.iter()))
}

fn delete_samples_before(
    connection: &Connection,
    ids: &[String],
    cutoff: i64,
) -> rusqlite::Result<usize> {
    // 只有普通滚动数据参与 7 天清理；结果组的样本由用户手动删除。
    let mut statement =
        connection.prepare("DELETE FROM samples WHERE host = ?1 AND ts < ?2 AND run IS NULL")?;
    let mut deleted = 0;
    for id in ids {
        deleted += statement.execute(params![id, cutoff])?;
    }
    Ok(deleted)
}

fn database_error(path: &Path, error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "database",
        format!("本地数据库：{error}（{}）", path.display()),
    )
}

/// 在 schema 升级前把当前库复制为 `pingledger.db.bak-v<旧版本>`。
///
/// 全新库、已是当前版本的库和未来版本的库都不需要备份；同名备份已存在时保留第一次的备份。
/// 使用 SQLite 备份接口而不是直接拷文件，确保 WAL 中尚未 checkpoint 的数据也进入备份。
fn backup_before_migration(connection: &Connection, path: &Path) -> DatabaseResult<()> {
    let version: i32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let has_tables: bool = connection.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*'
        )",
        [],
        |row| row.get(0),
    )?;
    if !has_tables {
        return Ok(());
    }

    let backup = path.with_extension(format!("db.bak-v{version}"));
    if backup.exists() {
        return Ok(());
    }
    let file_name = backup
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "备份路径无效"))?
        .to_string_lossy()
        .into_owned();
    let temporary = backup.with_file_name(format!("{file_name}.tmp"));
    let _ = std::fs::remove_file(&temporary);

    let result = (|| -> DatabaseResult<()> {
        let mut destination = Connection::open(&temporary)?;
        let backup = Backup::new(connection, &mut destination)?;
        backup.run_to_completion(256, Duration::from_millis(5), None)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    std::fs::rename(&temporary, &backup)?;
    Ok(())
}

fn open_connection(path: &Path) -> DatabaseResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(3))?;
    if connection.is_readonly(DatabaseName::Main)? {
        return Err("数据库为只读".into());
    }
    backup_before_migration(&connection, path)?;
    migrate(&mut connection)?;
    // 默认 auto_vacuum = NONE 时，删除结果后空闲页永远不会还给系统。
    // 切到 INCREMENTAL（pragma 值 2）需要一次 VACUUM；之后由各删除操作按需回收。
    let auto_vacuum: i32 = connection.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?;
    if auto_vacuum != 2 {
        // 一次性切换；失败（例如磁盘空间不足）不影响启动，下次启动会再试。
        let _ = connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;");
    }
    let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err("无法启用 WAL 日志".into());
    }
    // WAL + NORMAL：进程崩溃不会丢已提交的样本，只在系统掉电时可能丢最近几条。
    // 默认的 FULL 会让每条样本都 fsync，短间隔多目标时成为主要磁盘负载。
    connection.execute_batch("PRAGMA synchronous = NORMAL;")?;
    Ok(connection)
}

/// 把 freelist 里的空闲页还给系统；auto_vacuum = INCREMENTAL 时需要显式触发。
/// 该 pragma 每回收一页返回一行，必须把结果集读完才会全部回收。
/// 回收失败不影响删除本身，下次删除或下次启动会再尝试。
fn reclaim_space(connection: &Connection) {
    let Ok(mut statement) = connection.prepare("PRAGMA incremental_vacuum") else {
        return;
    };
    let Ok(mut rows) = statement.query([]) else {
        return;
    };
    while matches!(rows.next(), Ok(Some(_))) {}
}

fn migrate(connection: &mut Connection) -> DatabaseResult<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current: i32 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(format!(
            "不支持的数据库版本 {current}（schema {current}，当前应用最高支持 {SCHEMA_VERSION}）。\
             该数据由更新版本的 PingLedger 创建，请使用新版应用打开；如需回退，请先备份 data 目录。"
        )
        .into());
    }
    let mut version = current;
    if version == 0 {
        let empty: bool = transaction.query_row(
            "SELECT NOT EXISTS (
                SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*'
            )",
            [],
            |row| row.get(0),
        )?;
        if empty {
            transaction.execute_batch(
                "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
                 CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT, run INTEGER);
                 CREATE TABLE runs(
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    started_at INTEGER NOT NULL,
                    ended_at INTEGER,
                    interval_ms INTEGER NOT NULL,
                    timeout_ms INTEGER NOT NULL,
                    packets INTEGER NOT NULL,
                    target_count INTEGER NOT NULL
                 );
                 CREATE INDEX idx_samples ON samples(host, ts);
                 CREATE INDEX idx_sample_runs ON samples(run, host, ts);",
            )?;
            version = SCHEMA_VERSION;
        } else {
            transaction.prepare("SELECT id, value FROM settings LIMIT 0")?;
            transaction.prepare("SELECT rowid, host, ts, ms FROM samples LIMIT 0")?;
            transaction.execute("ALTER TABLE samples ADD COLUMN status TEXT", [])?;
            transaction.execute(
                "CREATE INDEX IF NOT EXISTS idx_samples ON samples(host, ts)",
                [],
            )?;
            version = 1;
        }
    }
    if version == 1 {
        transaction.execute("ALTER TABLE samples ADD COLUMN run INTEGER", [])?;
        transaction.execute_batch(
            "CREATE TABLE runs(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                started_at INTEGER NOT NULL,
                ended_at INTEGER,
                interval_ms INTEGER NOT NULL,
                timeout_ms INTEGER NOT NULL,
                packets INTEGER NOT NULL,
                target_count INTEGER NOT NULL
             );
             CREATE INDEX idx_sample_runs ON samples(run, host, ts);",
        )?;
        version = SCHEMA_VERSION;
    }
    // 最终版本的结构检查：手工改坏或缺表的库在这里就报错，不进入运行期。
    transaction.prepare("SELECT id, value FROM settings LIMIT 0")?;
    transaction.prepare("SELECT rowid, host, ts, ms, status, run FROM samples LIMIT 0")?;
    transaction.prepare(
        "SELECT id, name, started_at, ended_at, interval_ms, timeout_ms, packets, target_count
         FROM runs LIMIT 0",
    )?;
    transaction.pragma_update(None, "user_version", version)?;
    transaction.commit()?;
    Ok(())
}

fn read_history(connection: &Connection, id: &str, since: i64) -> rusqlite::Result<Vec<Sample>> {
    let mut query = connection.prepare(
        "SELECT ts, ms, status FROM samples WHERE host = ?1 AND ts >= ?2
         ORDER BY ts DESC, rowid DESC LIMIT ?3",
    )?;
    let rows = query.query_map(params![id, since, HISTORY_LIMIT], sample_row)?;
    let mut samples = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    samples.reverse();
    Ok(samples)
}

fn read_run_samples(
    connection: &Connection,
    id: &str,
    run: i64,
) -> rusqlite::Result<Vec<Sample>> {
    let mut query = connection.prepare(
        "SELECT ts, ms, status FROM samples WHERE host = ?1 AND run = ?2 ORDER BY ts, rowid",
    )?;
    let samples = query
        .query_map(params![id, run], sample_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(samples)
}

/// 旧空值混有解析失败和 DNS 错误，无法确认是否发出探测。
/// 状态与延迟不一致时按状态归类并丢弃延迟，避免一条脏行让整个时间窗加载失败。
fn sample_row(row: &rusqlite::Row) -> rusqlite::Result<Sample> {
    let ms: Option<f64> = row.get(1)?;
    let status: Option<String> = row.get(2)?;
    let (status, ms) = match (status.as_deref(), ms) {
        (Some("timeout"), _) => (ProbeStatus::Timeout, None),
        (Some("unreachable"), _) => (ProbeStatus::Unreachable, None),
        (_, Some(ms)) if ms.is_finite() && ms >= 0.0 => (ProbeStatus::Reply, Some(ms)),
        _ => (ProbeStatus::LegacyUnknown, None),
    };
    Ok(Sample {
        ts: row.get(0)?,
        ms,
        status,
    })
}

fn read_run(connection: &Connection, id: i64) -> rusqlite::Result<Option<RunRecord>> {
    connection
        .query_row(
            "SELECT r.id, r.name, r.started_at, r.ended_at, r.interval_ms, r.timeout_ms,
                    r.packets,
                    (SELECT COUNT(DISTINCT host) FROM samples s WHERE s.run = r.id),
                    (SELECT COUNT(*) FROM samples s WHERE s.run = r.id)
             FROM runs r WHERE r.id = ?1",
            [id],
            run_row,
        )
        .optional()
}

fn run_row(row: &rusqlite::Row) -> rusqlite::Result<RunRecord> {
    Ok(RunRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        interval_ms: row.get::<_, i64>(4)? as u64,
        timeout_ms: row.get::<_, i64>(5)? as u32,
        packets: row.get::<_, i64>(6)? as u64,
        target_count: row.get::<_, i64>(7)? as usize,
        sample_count: row.get::<_, i64>(8)? as usize,
    })
}

fn bucket_width(window: i64) -> i64 {
    let window = window.max(1);
    for width in NICE_BUCKETS {
        if (window + width - 1) / width <= MAX_BUCKETS as i64 {
            return width;
        }
    }
    ((window + MAX_BUCKETS as i64 - 1) / MAX_BUCKETS as i64).max(1)
}

fn compute_stats(
    rows: impl Iterator<Item = rusqlite::Result<Sample>>,
    since: i64,
    until: i64,
    bucket: Option<i64>,
) -> rusqlite::Result<WindowStats> {
    // 指定桶宽时按用户选择的粒度聚合，否则自动挑一个不超过 160 个桶的宽度。
    let fixed = bucket.filter(|value| *value > 0);
    let width = fixed.unwrap_or_else(|| bucket_width(until - since));
    // 固定粒度按整点对齐（以 epoch 为原点），自动模式仍从窗口起点开始。
    let origin = if fixed.is_some() { 0 } else { since };
    let mut buckets: BTreeMap<i64, BucketAccum> = BTreeMap::new();
    let mut replies = 0_usize;
    let mut lost = 0_usize;
    let mut total = 0_f64;
    let mut minimum: Option<f64> = None;
    let mut maximum: Option<f64> = None;
    let mut previous: Option<f64> = None;
    let mut difference = 0_f64;
    let mut pairs = 0_usize;
    let mut last: Option<Sample> = None;
    let mut delays: Vec<f64> = Vec::new();

    for row in rows {
        let sample = row?;
        let index = (sample.ts - origin).div_euclid(width);
        let bucket = buckets.entry(index).or_default();
        last = Some(sample.clone());
        match (sample.status, sample.ms) {
            (ProbeStatus::Reply, Some(ms)) => {
                replies += 1;
                total += ms;
                minimum = Some(minimum.map_or(ms, |value| value.min(ms)));
                maximum = Some(maximum.map_or(ms, |value| value.max(ms)));
                if let Some(prev) = previous {
                    difference += (ms - prev).abs();
                    pairs += 1;
                }
                previous = Some(ms);
                delays.push(ms);
                bucket.replies += 1;
                bucket.total += ms;
                bucket.minimum = Some(bucket.minimum.map_or(ms, |value| value.min(ms)));
                bucket.maximum = Some(bucket.maximum.map_or(ms, |value| value.max(ms)));
            }
            (ProbeStatus::Timeout | ProbeStatus::Unreachable, _) => {
                lost += 1;
                previous = None;
                bucket.lost += 1;
            }
            _ => previous = None,
        }
    }

    delays.sort_by(|left, right| left.total_cmp(right));
    let p95 = if replies > 0 {
        let index = ((replies as f64 * 0.95).ceil() as usize).saturating_sub(1);
        delays.get(index).copied()
    } else {
        None
    };
    let summary = WindowSummary {
        count: replies + lost,
        replies,
        lost,
        average: (replies > 0).then(|| total / replies as f64),
        minimum,
        maximum,
        p95,
        jitter: (pairs > 0).then(|| difference / pairs as f64),
        last,
    };
    let points = buckets
        .into_iter()
        .map(|(index, bucket)| TrendPoint {
            ts: origin + index * width,
            average: (bucket.replies > 0).then(|| bucket.total / bucket.replies as f64),
            minimum: bucket.minimum,
            maximum: bucket.maximum,
            count: bucket.replies + bucket.lost,
            lost: bucket.lost,
        })
        .collect();
    Ok(WindowStats { summary, points })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn migrates_original_schema_with_data_and_stable_order() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
             CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL);
             CREATE INDEX idx_samples ON samples(host, ts);
             INSERT INTO settings VALUES(1, 'original');
             INSERT INTO samples VALUES('host-id', 100, 1.0), ('host-id', 100, NULL);",
        )
        .unwrap();
        migrate(&mut db).unwrap();
        migrate(&mut db).unwrap();
        assert_eq!(
            db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM runs", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM samples WHERE run IS NULL", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT value FROM settings WHERE id = 1", [], |row| row
                .get::<_, String>(
                0
            ))
            .unwrap(),
            "original"
        );
        assert_eq!(
            read_history(&db, "host-id", 100).unwrap(),
            vec![
                Sample {
                    ts: 100,
                    ms: Some(1.0),
                    status: ProbeStatus::Reply
                },
                Sample {
                    ts: 100,
                    ms: None,
                    status: ProbeStatus::LegacyUnknown
                },
            ]
        );
    }

    #[test]
    fn backs_up_before_upgrading_a_previous_schema() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("data").join("pingledger.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
                     CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT);
                     INSERT INTO settings VALUES(1, 'kept');
                     INSERT INTO samples VALUES('host-id', 100, 1.0, 'reply');
                     PRAGMA user_version = 1;",
                )
                .unwrap();
        }

        let database = Database::open(path.clone()).unwrap();
        let backup_path = path.with_extension("db.bak-v1");
        assert!(backup_path.exists());

        {
            let backup = Connection::open(&backup_path).unwrap();
            assert_eq!(
                backup
                    .pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
                    .unwrap(),
                1
            );
            assert_eq!(
                backup
                    .query_row("SELECT value FROM settings WHERE id = 1", [], |row| row
                        .get::<_, String>(0))
                    .unwrap(),
                "kept"
            );
            assert_eq!(
                backup
                    .query_row("SELECT COUNT(*) FROM samples", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                1
            );
        }

        let connection = database.connection.lock().unwrap();
        assert_eq!(
            connection
                .pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
                .unwrap(),
            SCHEMA_VERSION
        );
        assert_eq!(
            connection
                .query_row("SELECT value FROM settings WHERE id = 1", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "kept"
        );
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM samples WHERE run IS NULL", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(connection.prepare("SELECT id FROM runs LIMIT 0").is_ok());
    }

    #[test]
    fn skips_backup_for_new_and_current_databases() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("pingledger.db");

        drop(Database::open(path.clone()).unwrap());
        assert!(!path.with_extension("db.bak-v0").exists());

        drop(Database::open(path.clone()).unwrap());
        assert!(!path.with_extension("db.bak-v2").exists());
    }

    #[test]
    fn keeps_an_existing_backup_file() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("pingledger.db");
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
                     CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT);
                     PRAGMA user_version = 1;",
                )
                .unwrap();
        }
        let backup_path = path.with_extension("db.bak-v1");
        std::fs::write(&backup_path, b"marker").unwrap();

        drop(Database::open(path.clone()).unwrap());
        assert_eq!(std::fs::read_to_string(&backup_path).unwrap(), "marker");
    }

    #[test]
    fn deletes_samples_of_one_host_only() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT);
                 INSERT INTO samples VALUES
                    ('a', 1, 1.0, 'reply'),
                    ('a', 2, 2.0, 'reply'),
                    ('b', 3, 3.0, 'reply');",
            )
            .unwrap();

        assert_eq!(delete_samples(&connection, "a").unwrap(), 2);
        assert!(read_history(&connection, "a", 0).unwrap().is_empty());
        assert_eq!(read_history(&connection, "b", 0).unwrap().len(), 1);
        // 重复删除是幂等的，不会误删别的目标。
        assert_eq!(delete_samples(&connection, "a").unwrap(), 0);
    }

    #[test]
    fn prunes_only_samples_without_a_live_host() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT);
                 INSERT INTO samples VALUES
                    ('a', 1, 1.0, 'reply'),
                    ('b', 2, 2.0, 'reply'),
                    ('c', 3, 3.0, 'reply');",
            )
            .unwrap();

        assert_eq!(
            delete_orphan_samples(&connection, &["a".to_string()]).unwrap(),
            2
        );
        assert_eq!(read_history(&connection, "a", 0).unwrap().len(), 1);
        // 配置里一个目标都没有时，说明样本都可回收。
        assert_eq!(delete_orphan_samples(&connection, &[]).unwrap(), 1);
        assert!(read_history(&connection, "a", 0).unwrap().is_empty());
    }

    #[test]
    fn forget_samples_ignores_empty_id_and_reports_deleted_rows() {
        let database = memory_database();
        let sample = Sample {
            ts: 1,
            ms: Some(1.0),
            status: ProbeStatus::Reply,
        };
        database.store_sample("a", &sample, None).unwrap();
        database.store_sample("b", &sample, None).unwrap();

        assert_eq!(database.forget_samples("").unwrap(), 0);
        assert_eq!(database.forget_samples("a").unwrap(), 1);
        assert_eq!(database.forget_samples("a").unwrap(), 0);
        assert_eq!(database.history("b", 0).unwrap().len(), 1);
    }

    #[test]
    fn prunes_only_samples_older_than_cutoff() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT, run INTEGER);
                 CREATE INDEX idx_samples ON samples(host, ts);
                 INSERT INTO samples(host, ts, ms, status) VALUES
                    ('a', 10, 1.0, 'reply'),
                    ('a', 20, 2.0, 'reply'),
                    ('b', 10, 1.0, 'reply');
                 INSERT INTO samples(host, ts, ms, status, run) VALUES
                    ('a', 10, 3.0, 'reply', 7);",
            )
            .unwrap();

        assert_eq!(
            delete_samples_before(&connection, &["a".to_string()], 20).unwrap(),
            1
        );
        assert_eq!(read_history(&connection, "a", 0).unwrap().len(), 2);
        // 只处理传入的目标，其他目标不受影响。
        assert_eq!(read_history(&connection, "b", 0).unwrap().len(), 1);
        assert_eq!(
            delete_samples_before(&connection, &[], 100).unwrap(),
            0
        );
        // 命名记录的样本不参与按时清理，仍在库里。
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM samples WHERE run = 7", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn reads_multiple_histories_and_tolerates_inconsistent_rows() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT);
                 INSERT INTO samples VALUES
                    ('a', 1, 1.0, 'reply'),
                    ('a', 2, 9.0, 'timeout'),
                    ('a', 3, NULL, 'reply'),
                    ('b', 1, 2.0, 'unreachable');",
            )
            .unwrap();
        let database = Database {
            path: PathBuf::from("<memory>"),
            connection: Mutex::new(connection),
        };

        let histories = database
            .histories(&["a".to_string(), "b".to_string(), "missing".to_string()], 0)
            .unwrap();
        assert_eq!(histories.len(), 3);
        let a = &histories["a"];
        assert_eq!(a.len(), 3);
        assert_eq!((a[0].status, a[0].ms), (ProbeStatus::Reply, Some(1.0)));
        // 状态与延迟不一致时以状态为准，不丢整段时间窗。
        assert_eq!((a[1].status, a[1].ms), (ProbeStatus::Timeout, None));
        assert_eq!((a[2].status, a[2].ms), (ProbeStatus::LegacyUnknown, None));
        assert_eq!(histories["b"][0].status, ProbeStatus::Unreachable);
        assert!(histories["missing"].is_empty());
    }

    #[test]
    fn rejects_partial_and_future_schemas_without_migrating() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL)", [])
            .unwrap();
        assert!(migrate(&mut db).is_err());
        assert!(db.prepare("SELECT status FROM samples").is_err());
        db.pragma_update(None, "user_version", 3).unwrap();
        let message = migrate(&mut db).unwrap_err().to_string();
        assert!(message.contains("版本 3"));
        assert!(message.contains("请使用新版应用"));
        assert_eq!(
            db.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
                .unwrap(),
            3
        );
    }

    fn memory_database() -> Database {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
                 CREATE TABLE samples(host TEXT, ts INTEGER, ms REAL, status TEXT, run INTEGER);
                 CREATE TABLE runs(
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    started_at INTEGER NOT NULL,
                    ended_at INTEGER,
                    interval_ms INTEGER NOT NULL,
                    timeout_ms INTEGER NOT NULL,
                    packets INTEGER NOT NULL,
                    target_count INTEGER NOT NULL
                 );
                 CREATE INDEX idx_samples ON samples(host, ts);
                 CREATE INDEX idx_sample_runs ON samples(run, host, ts);",
            )
            .unwrap();
        Database {
            path: PathBuf::from("<memory>"),
            connection: Mutex::new(connection),
        }
    }

    #[test]
    fn finishes_resumes_and_renames_runs() {
        let database = memory_database();
        let id = database.create_run("", 1_000, 1_000, 1_000, 5, 2).unwrap();
        let sample = Sample {
            ts: 1_100,
            ms: Some(2.0),
            status: ProbeStatus::Reply,
        };
        database.store_sample("a", &sample, Some(id)).unwrap();
        database.store_sample("a", &sample, None).unwrap();

        let finished = database
            .finish_run(id, 2_000, "2026-12-01 11:25:43")
            .unwrap()
            .unwrap();
        assert_eq!(finished.name, "2026-12-01 11:25:43");
        assert_eq!(finished.ended_at, Some(2_000));
        assert_eq!(finished.sample_count, 1);
        // 目标数按该组样本里的去重目标统计，而不是创建时计划的数量。
        assert_eq!(finished.target_count, 1);

        // 重复结束不会改名，也不会覆盖第一次的结束时间。
        let again = database
            .finish_run(id, 9_000, "另一个时间")
            .unwrap()
            .unwrap();
        assert_eq!(again.name, "2026-12-01 11:25:43");
        assert_eq!(again.ended_at, Some(2_000));

        let renamed = database.rename_run(id, "晚高峰").unwrap().unwrap();
        assert_eq!(renamed.name, "晚高峰");

        // 继续：清空结束时间、保留名称，并记录本次的间隔/超时/包数。
        let resumed = database.resume_run(id, 500, 800, 3).unwrap().unwrap();
        assert_eq!(resumed.ended_at, None);
        assert_eq!(resumed.name, "晚高峰");
        assert_eq!(resumed.interval_ms, 500);
        assert_eq!(resumed.timeout_ms, 800);
        assert_eq!(resumed.packets, 3);

        let detail = database.run_stats(id).unwrap();
        assert_eq!(detail.run.id, id);
        assert_eq!(detail.stats["a"].summary.count, 1);
        assert_eq!(detail.stats["a"].summary.replies, 1);
        assert_eq!(database.run_samples("a", id).unwrap().len(), 1);
        assert_eq!(database.run_samples("a", id + 1).unwrap().len(), 0);

        // 继续时填表只取该组的样本。
        let histories = database
            .run_histories(id, &["a".to_string(), "b".to_string()])
            .unwrap();
        assert_eq!(histories["a"].len(), 1);
        assert!(histories["b"].is_empty());

        // run 过滤不会混入普通样本。
        let stats = database.window_stats("a", 0, 10_000, Some(id), None).unwrap();
        assert_eq!(stats.summary.count, 1);
        let all = database.window_stats("a", 0, 10_000, None, None).unwrap();
        assert_eq!(all.summary.count, 2);

        assert_eq!(database.delete_run(id).unwrap(), 1);
        assert!(database.list_runs().unwrap().is_empty());
        assert!(database.get_run(id).unwrap().is_none());
    }

    #[test]
    fn lists_unfinished_runs_first_then_latest_end() {
        let database = memory_database();
        let old = database.create_run("旧", 1_000, 1_000, 1_000, 0, 1).unwrap();
        database.finish_run(old, 2_000, "旧").unwrap();
        let next = database.create_run("新", 3_000, 1_000, 1_000, 0, 1).unwrap();
        database.finish_run(next, 4_000, "新").unwrap();
        let open = database.create_run("", 5_000, 1_000, 1_000, 0, 1).unwrap();

        let ids: Vec<i64> = database
            .list_runs()
            .unwrap()
            .iter()
            .map(|run| run.id)
            .collect();
        assert_eq!(ids, vec![open, next, old]);
        assert_eq!(database.list_runs().unwrap()[0].name, "");
    }

    #[test]
    fn counts_targets_from_the_run_samples() {
        let database = memory_database();
        // 创建时计划 3 个目标，但只有 2 个真正产生了样本。
        let id = database.create_run("", 1_000, 1_000, 1_000, 0, 3).unwrap();
        let sample = Sample {
            ts: 1_100,
            ms: Some(1.0),
            status: ProbeStatus::Reply,
        };
        for host in ["a", "b"] {
            database.store_sample(host, &sample, Some(id)).unwrap();
        }
        assert_eq!(database.get_run(id).unwrap().unwrap().target_count, 2);
        assert_eq!(database.list_runs().unwrap()[0].target_count, 2);

        // 删掉目标 b 的历史后，组里的目标数跟着减少。
        database.forget_samples("b").unwrap();
        assert_eq!(database.get_run(id).unwrap().unwrap().target_count, 1);
        assert_eq!(database.get_run(id).unwrap().unwrap().sample_count, 1);
    }

    #[test]
    fn marks_run_targets_that_are_no_longer_enabled() {
        let database = memory_database();
        let id = database.create_run("", 1_000, 1_000, 1_000, 0, 2).unwrap();
        let sample = Sample {
            ts: 1_100,
            ms: Some(1.0),
            status: ProbeStatus::Reply,
        };
        for host in ["a", "b"] {
            database.store_sample(host, &sample, Some(id)).unwrap();
        }
        // 只有 b 被取消勾选时，该组标注 1 个未勾选目标。
        let counts = database.unchecked_target_counts(&["b".to_string()]).unwrap();
        assert_eq!(counts.get(&id), Some(&1));
        // 没有取消勾选的目标、或与任何样本无关时不产生标注。
        assert!(database.unchecked_target_counts(&[]).unwrap().is_empty());
        assert!(database
            .unchecked_target_counts(&["c".to_string()])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn resets_samples_of_a_single_run_only() {
        let database = memory_database();
        let first = database.create_run("一", 1_000, 1_000, 1_000, 0, 2).unwrap();
        let second = database.create_run("二", 2_000, 1_000, 1_000, 0, 2).unwrap();
        let sample = Sample {
            ts: 1_100,
            ms: Some(1.0),
            status: ProbeStatus::Reply,
        };
        for run in [first, second] {
            for host in ["a", "b"] {
                database.store_sample(host, &sample, Some(run)).unwrap();
            }
        }
        assert_eq!(
            database.run_targets(first).unwrap(),
            vec!["a".to_string(), "b".to_string()]
        );

        assert_eq!(database.reset_run_samples("a", first).unwrap(), 1);
        // 只清掉该结果里的该目标，另一个结果不受影响。
        assert!(database.run_samples("a", first).unwrap().is_empty());
        assert_eq!(database.run_samples("a", second).unwrap().len(), 1);
        assert_eq!(database.run_targets(first).unwrap(), vec!["b".to_string()]);
    }

    #[test]
    fn converts_existing_databases_to_incremental_vacuum() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("pingledger.db");
        {
            let database = Database::open(path.clone()).unwrap();
            let mode: i32 = database
                .lock()
                .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
                .unwrap();
            assert_eq!(mode, 2);
        }
        // 模拟旧库：改回 NONE（需 VACUUM 生效），重新打开时应自动切回 INCREMENTAL。
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .execute_batch("PRAGMA auto_vacuum = NONE; VACUUM;")
                .unwrap();
            let mode: i32 = connection
                .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
                .unwrap();
            assert_eq!(mode, 0);
        }
        let reopened = Database::open(path).unwrap();
        let mode: i32 = reopened
            .lock()
            .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, 2);
    }

    #[test]
    fn reclaims_free_pages_after_deleting_a_run() {
        let directory = tempdir().unwrap();
        let database = Database::open(directory.path().join("pingledger.db")).unwrap();
        let run = database.create_run("", 1_000, 1_000, 1_000, 0, 1).unwrap();
        let sample = Sample {
            ts: 1_100,
            ms: Some(1.0),
            status: ProbeStatus::Reply,
        };
        for index in 0..400 {
            let mut row = sample.clone();
            row.ts = 1_100 + index;
            database.store_sample("a", &row, Some(run)).unwrap();
        }
        let pages_before: i64 = database
            .lock()
            .query_row("PRAGMA page_count", [], |row| row.get(0))
            .unwrap();

        database.delete_run(run).unwrap();
        let connection = database.lock();
        let free: i64 = connection
            .query_row("PRAGMA freelist_count", [], |row| row.get(0))
            .unwrap();
        let pages_after: i64 = connection
            .query_row("PRAGMA page_count", [], |row| row.get(0))
            .unwrap();
        assert_eq!(free, 0);
        assert!(pages_after < pages_before);
    }

    #[test]
    fn honors_a_fixed_bucket_width() {
        let database = memory_database();
        let start = 1_000_000_i64;
        let sample = Sample {
            ts: 0,
            ms: Some(10.0),
            status: ProbeStatus::Reply,
        };
        for index in 0..10_i64 {
            let mut row = sample.clone();
            row.ts = start + index * 60_000;
            database.store_sample("a", &row, None).unwrap();
        }
        let stats = database
            .window_stats("a", start, start + 600_000, None, Some(300_000))
            .unwrap();
        // 固定 5 分钟桶按整点对齐：900000 / 1200000 / 1500000 各一桶。
        assert_eq!(stats.points.len(), 3);
        assert_eq!(stats.points[0].ts, 900_000);
        assert_eq!(stats.points[1].ts - stats.points[0].ts, 300_000);
        assert_eq!(stats.points[0].ts % 300_000, 0);
    }

    #[test]
    fn computes_window_summary_and_buckets() {
        let database = memory_database();
        let start = 1_000_000_i64;
        for index in 0..60_i64 {
            let sample = if index == 30 {
                Sample {
                    ts: start + index * 10_000,
                    ms: None,
                    status: ProbeStatus::Timeout,
                }
            } else {
                Sample {
                    ts: start + index * 10_000,
                    ms: Some(index as f64),
                    status: ProbeStatus::Reply,
                }
            };
            database.store_sample("a", &sample, None).unwrap();
        }

        let stats = database.window_stats("a", start, start + 600_000, None, None).unwrap();
        assert_eq!(stats.summary.count, 60);
        assert_eq!(stats.summary.replies, 59);
        assert_eq!(stats.summary.lost, 1);
        assert_eq!(stats.summary.minimum, Some(0.0));
        assert_eq!(stats.summary.maximum, Some(59.0));
        assert_eq!(stats.summary.p95, Some(57.0));
        assert_eq!(stats.summary.jitter, Some(1.0));
        assert_eq!(stats.summary.last.as_ref().unwrap().ts, start + 59 * 10_000);
        assert!(!stats.points.is_empty());
        assert!(stats.points.len() <= MAX_BUCKETS);
        assert_eq!(stats.points[0].ts, start);
        // 10 分钟窗口应选 5 秒桶，样本每 10 秒一条，相邻有点的桶间隔 10 秒。
        assert_eq!(stats.points[1].ts - stats.points[0].ts, 10_000);
        assert!(stats.points.iter().all(|point| point.ts >= start));
    }
}
