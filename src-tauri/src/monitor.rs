use crate::{database::Database, icmp, CommandError, ProbeStatus, Sample};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter};

/// 与原来的前端调度保持一致：每批最多同时探测 16 个目标。
const BATCH_SIZE: usize = 16;
const MIN_INTERVAL_MS: u64 = 250;
pub(crate) const MAX_INTERVAL_MS: u64 = 2_147_483_647;
const MIN_TIMEOUT_MS: u32 = 100;
const MAX_TIMEOUT_MS: u32 = 5_000;
/// 单目标探测次数上限；0 表示不限制。
pub(crate) const MAX_PACKETS: u64 = 100_000;
/// 活跃目标的历史保留 7 天，覆盖界面最长的「最近 7 天」窗口。
const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
const PRUNE_EVERY: Duration = Duration::from_secs(3_600);
/// 没有启用目标时的空转周期：只用于感知配置变化，不发起探测。
const IDLE_RECHECK: Duration = Duration::from_millis(500);

pub(crate) const PROBE_EVENT: &str = "probe-result";
/// 达到用户指定的包数后停止；前端据此把界面切回「未运行」。
pub(crate) const FINISHED_EVENT: &str = "monitor-finished";

#[derive(Clone, serde::Serialize)]
pub(crate) struct FinishedPayload {
    pub(crate) rounds: u64,
}

type ProbeFn = fn(&str, u32, &AtomicBool) -> Result<(ProbeStatus, Option<f64>), CommandError>;
type Sink = Arc<dyn Fn(ProbeOutcome) + Send + Sync>;
type FinishSink = Arc<dyn Fn(u64) + Send + Sync>;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct MonitorTarget {
    pub(crate) id: String,
    pub(crate) host: String,
}

/// 单个目标的探测结果：成功时带样本，失败时带错误码，前端据此更新行内状态。
#[derive(Clone, serde::Serialize)]
pub(crate) struct ProbeOutcome {
    pub(crate) id: String,
    pub(crate) sample: Option<Sample>,
    pub(crate) error: Option<CommandError>,
}

#[derive(Clone)]
struct Config {
    interval_ms: u64,
    timeout_ms: u32,
    targets: Vec<MonitorTarget>,
    /// 每目标探测次数；0 表示持续监测。
    packets: u64,
    /// 本次运行写入的结果组；未开启保存时为空。
    run: Option<i64>,
    /// 是否写库；关闭时样本只推送给界面。
    persist: bool,
}

/// 探测循环的共享状态。工作线程只在 Rust 侧运行，
/// 不受 WebView 最小化后的 JS 定时器节流影响。
pub(crate) struct Monitor {
    shared: Arc<Shared>,
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Clone for Monitor {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            worker: Arc::clone(&self.worker),
        }
    }
}

struct Shared {
    config: Mutex<Config>,
    /// 停止调度新批次；已在途的探测会跑完并落库。
    stop: AtomicBool,
    /// 用于唤醒等待中的工作线程，避免长间隔时暂停要等到下一轮。
    gate: Mutex<()>,
    wake: Condvar,
}

impl Monitor {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                config: Mutex::new(Config {
                    interval_ms: 1_000,
                    timeout_ms: 1_000,
                    targets: Vec::new(),
                    packets: 0,
                    run: None,
                    persist: true,
                }),
                stop: AtomicBool::new(false),
                gate: Mutex::new(()),
                wake: Condvar::new(),
            }),
            worker: Arc::new(Mutex::new(None)),
        }
    }

    /// 停止调度并取回工作线程。返回的句柄需要 `join` 才算真正停下来，
    /// 调用方应放到阻塞线程里等待，避免卡住 UI。
    pub(crate) fn take_worker(&self) -> Option<JoinHandle<()>> {
        self.shared.request_stop();
        lock(&self.worker).take()
    }

    /// 关闭应用时只发停止信号，不等待在途探测。
    pub(crate) fn stop_now(&self) {
        self.shared.request_stop();
    }

    pub(crate) fn update(&self, interval_ms: u64, timeout_ms: u32, targets: Vec<MonitorTarget>) {
        // 运行中增删目标不改变本次的包数上限、记录归属和保存策略。
        let mut config = lock(&self.shared.config);
        config.interval_ms = interval_ms;
        config.timeout_ms = timeout_ms;
        config.targets = targets;
    }

    pub(crate) fn launch(
        &self,
        app: AppHandle,
        database: Arc<Database>,
        shutdown: Arc<AtomicBool>,
        interval_ms: u64,
        timeout_ms: u32,
        targets: Vec<MonitorTarget>,
        packets: u64,
        run: Option<i64>,
        persist: bool,
    ) {
        let probe_app = app.clone();
        let sink: Sink = Arc::new(move |outcome: ProbeOutcome| {
            let _ = probe_app.emit(PROBE_EVENT, outcome);
        });
        let finish_app = app;
        let finished: FinishSink = Arc::new(move |rounds: u64| {
            let _ = finish_app.emit(FINISHED_EVENT, FinishedPayload { rounds });
        });
        self.launch_with(
            sink, database, shutdown, interval_ms, timeout_ms, targets, packets, run, persist,
            icmp::probe, finished,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_with(
        &self,
        sink: Sink,
        database: Arc<Database>,
        shutdown: Arc<AtomicBool>,
        interval_ms: u64,
        timeout_ms: u32,
        targets: Vec<MonitorTarget>,
        packets: u64,
        run: Option<i64>,
        persist: bool,
        probe: ProbeFn,
        finished: FinishSink,
    ) {
        *lock(&self.shared.config) = Config {
            interval_ms,
            timeout_ms,
            targets,
            packets,
            run,
            persist,
        };
        self.shared.stop.store(false, Ordering::Release);
        let shared = Arc::clone(&self.shared);
        let worker = thread::spawn(move || worker_loop(sink, database, shared, shutdown, probe, finished));
        *lock(&self.worker) = Some(worker);
    }
}

pub(crate) fn validate(
    interval_ms: u64,
    timeout_ms: u32,
    targets: &[MonitorTarget],
    allow_empty: bool,
) -> Result<(), CommandError> {
    if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&interval_ms) {
        return Err(CommandError::new(
            "invalid_input",
            format!("探测间隔须在 {MIN_INTERVAL_MS}–{MAX_INTERVAL_MS} ms 内"),
        ));
    }
    if !(MIN_TIMEOUT_MS..=MAX_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(CommandError::new(
            "invalid_input",
            format!("超时须在 {MIN_TIMEOUT_MS}–{MAX_TIMEOUT_MS} ms 内"),
        ));
    }
    if !allow_empty && targets.is_empty() {
        return Err(CommandError::new("invalid_input", "没有启用的目标"));
    }
    Ok(())
}

pub(crate) fn validate_packets(packets: u64) -> Result<(), CommandError> {
    if packets > MAX_PACKETS {
        return Err(CommandError::new(
            "invalid_input",
            format!("每目标包数须在 0–{MAX_PACKETS} 内"),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct SettingsFile {
    hosts: Vec<ConfiguredHost>,
}

#[derive(Deserialize)]
struct ConfiguredHost {
    id: String,
    host: String,
}

/// 只允许探测当前配置里存在的目标：渲染层即使被注入也只能写回自己配置的行。
pub(crate) fn authorize(
    database: &Database,
    targets: &[MonitorTarget],
) -> Result<(), CommandError> {
    let raw = database.load_config()?;
    let configured: HashMap<String, String> = if raw.is_empty() {
        HashMap::new()
    } else {
        let settings: SettingsFile = serde_json::from_str(&raw).map_err(|_| {
            CommandError::new("invalid_input", "本地配置无法解析，请重启应用后再开始监测")
        })?;
        settings
            .hosts
            .into_iter()
            .map(|host| (host.id, host.host))
            .collect()
    };
    for target in targets {
        match configured.get(&target.id) {
            Some(host) if host == &target.host => {}
            _ => {
                return Err(CommandError::new(
                    "invalid_input",
                    format!("目标 {} 不在当前配置中，请重新开始监测", target.host),
                ))
            }
        }
    }
    Ok(())
}

/// 计算下一轮的计划时间：正常按周期推进；落后一个周期以上时对齐到当前时间，
/// 避免暂停/卡顿或间隔调小后连续补发。
fn schedule_next(previous: Instant, now: Instant, interval: Duration) -> Instant {
    let next = previous + interval;
    if now.saturating_duration_since(next) >= interval {
        now
    } else {
        next
    }
}

fn worker_loop(
    sink: Sink,
    database: Arc<Database>,
    shared: Arc<Shared>,
    shutdown: Arc<AtomicBool>,
    probe: ProbeFn,
    finished: FinishSink,
) {
    // 首次进入就先清理一次过期样本，之后每小时一次。
    let mut last_prune = Instant::now()
        .checked_sub(PRUNE_EVERY)
        .unwrap_or_else(Instant::now);
    // 包数上限和本次记录归属在启动时确定；运行中改目标不会改变它们。
    let (packets, run_id) = {
        let config = lock(&shared.config);
        (config.packets, config.run)
    };
    let mut rounds: u64 = 0;
    let mut completed: Option<u64> = None;
    // 绝对节拍：下一轮按计划时间推进，而不是本轮结束后再睡一个完整间隔；
    // 否则 Windows 计时器的唤醒延迟会变成每轮固定慢 ~10ms，整分钟少一条。
    let mut next_round = Instant::now();
    let mut applied_interval: Option<Duration> = None;

    'outer: while !shared.stopping() {
        let config = lock(&shared.config).clone();
        if config.targets.is_empty() {
            shared.sleep(IDLE_RECHECK);
            continue;
        }
        if last_prune.elapsed() >= PRUNE_EVERY {
            last_prune = Instant::now();
            prune(&database, &config.targets);
        }
        for batch in config.targets.chunks(BATCH_SIZE) {
            if shared.stopping() || shutdown.load(Ordering::Acquire) {
                break 'outer;
            }
            probe_batch(
                &sink,
                &database,
                &shutdown,
                batch,
                config.timeout_ms,
                probe,
                config.persist,
                run_id,
            );
        }
        rounds += 1;
        if packets > 0 && rounds >= packets {
            completed = Some(rounds);
            break;
        }
        if shared.stopping() {
            break;
        }
        let interval = Duration::from_millis(config.interval_ms);
        let now = Instant::now();
        // 间隔被改过就立即按新周期重新对齐，避免沿用旧的远 deadline。
        if matches!(applied_interval, Some(previous) if previous != interval) {
            next_round = now;
        }
        applied_interval = Some(interval);
        next_round = schedule_next(next_round, now, interval);
        if let Some(remaining) = next_round.checked_duration_since(now) {
            shared.sleep(remaining);
        }
    }

    // 暂停、完成和关闭都只停止探测；结果组由前端显式结束后才写入结束时间。
    if let Some(rounds) = completed {
        finished(rounds);
    }
}

fn probe_batch(
    sink: &Sink,
    database: &Arc<Database>,
    shutdown: &Arc<AtomicBool>,
    targets: &[MonitorTarget],
    timeout_ms: u32,
    probe: ProbeFn,
    persist: bool,
    run: Option<i64>,
) {
    thread::scope(|scope| {
        for target in targets {
            let sink = Arc::clone(sink);
            let database = Arc::clone(database);
            let shutdown = Arc::clone(shutdown);
            scope.spawn(move || {
                let outcome = probe_one(
                    &database,
                    &shutdown,
                    target,
                    timeout_ms,
                    probe,
                    persist,
                    run,
                );
                sink(outcome);
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn probe_one(
    database: &Database,
    shutdown: &AtomicBool,
    target: &MonitorTarget,
    timeout_ms: u32,
    probe: ProbeFn,
    persist: bool,
    run: Option<i64>,
) -> ProbeOutcome {
    let failure = |error: CommandError| ProbeOutcome {
        id: target.id.clone(),
        sample: None,
        error: Some(error),
    };
    let (status, ms) = match probe(&target.host, timeout_ms, shutdown) {
        Ok(result) => result,
        Err(error) => return failure(error),
    };
    // 关闭过程中取得的回包不再落库，避免退出时写入半截数据。
    if shutdown.load(Ordering::Acquire) {
        return failure(CommandError::new("closing", "应用正在关闭"));
    }
    let ts = match now_ms() {
        Ok(ts) => ts,
        Err(error) => return failure(error),
    };
    let sample = Sample { ts, ms, status };
    // 未开启保存时只把样本推给界面，不写数据库。
    if !persist {
        return ProbeOutcome {
            id: target.id.clone(),
            sample: Some(sample),
            error: None,
        };
    }
    match database.store_sample(&target.id, &sample, run) {
        Ok(()) => ProbeOutcome {
            id: target.id.clone(),
            sample: Some(sample),
            error: None,
        },
        Err(error) => failure(error),
    }
}

fn prune(database: &Database, targets: &[MonitorTarget]) {
    let Ok(now) = now_ms() else { return };
    let ids: Vec<String> = targets.iter().map(|target| target.id.clone()).collect();
    let _ = database.prune_before(&ids, now - RETENTION_MS);
}

pub(crate) fn now_ms() -> Result<i64, CommandError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CommandError::new("internal", "系统时间早于 Unix 纪元"))?;
    i64::try_from(elapsed.as_millis())
        .map_err(|_| CommandError::new("internal", "系统时间超出可记录范围"))
}

impl Shared {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake.notify_all();
    }

    /// 可被停止信号提前唤醒的睡眠，避免长间隔时暂停无响应。
    fn sleep(&self, duration: Duration) {
        let deadline = Instant::now() + duration;
        let mut guard = lock(&self.gate);
        loop {
            if self.stopping() {
                return;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            let (next, timeout) = self
                .wake
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
            if timeout.timed_out() {
                return;
            }
        }
    }
}

/// 互斥量中毒（某次持锁期间 panic）时继续使用内部数据，避免整个会话无法读写数据库。
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;

    fn target(id: &str, host: &str) -> MonitorTarget {
        MonitorTarget {
            id: id.to_owned(),
            host: host.to_owned(),
        }
    }

    #[test]
    fn advances_rounds_on_absolute_deadlines() {
        let base = Instant::now();
        let interval = Duration::from_millis(1_000);
        // 正常：下一轮 = 计划时间 + 间隔。
        assert_eq!(
            schedule_next(base, base + Duration::from_millis(120), interval),
            base + interval
        );
        // 轻微迟到：仍锚定原计划，下一轮会少睡一点补偿。
        assert_eq!(
            schedule_next(base, base + Duration::from_millis(1_050), interval),
            base + interval
        );
        // 落后超过一个周期：对齐到当前时间，不补发。
        let far = base + Duration::from_millis(2_400);
        assert_eq!(schedule_next(base, far, interval), far);
    }

    fn reply_probe(_: &str, _: u32, _: &AtomicBool) -> Result<(ProbeStatus, Option<f64>), CommandError> {
        Ok((ProbeStatus::Reply, Some(1.0)))
    }

    fn noop_finished() -> FinishSink {
        Arc::new(|_| {})
    }

    fn wait_for_rows(database: &Database, id: &str, rows: usize) -> Vec<Sample> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let samples = database.history(id, 0).unwrap();
            if samples.len() >= rows || Instant::now() >= deadline {
                return samples;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn rejects_invalid_settings() {
        let targets = [target("a", "127.0.0.1")];
        assert!(validate(249, 1_000, &targets, false).is_err());
        assert!(validate(1_000, 99, &targets, false).is_err());
        assert!(validate(1_000, 5_001, &targets, false).is_err());
        assert!(validate(1_000, 1_000, &[], false).is_err());
        assert!(validate(1_000, 1_000, &[], true).is_ok());
        assert!(validate(MAX_INTERVAL_MS, 1_000, &targets, false).is_ok());
        assert!(validate_packets(0).is_ok());
        assert!(validate_packets(MAX_PACKETS).is_ok());
        assert!(validate_packets(MAX_PACKETS + 1).is_err());
    }

    #[test]
    fn only_accepts_targets_from_the_saved_config() {
        let directory = tempdir().unwrap();
        let database = Database::open(directory.path().join("pingledger.db")).unwrap();
        database
            .save_config(r#"{"hosts":[{"id":"a","host":"127.0.0.1","active":true}]}"#)
            .unwrap();

        assert!(authorize(&database, &[target("a", "127.0.0.1")]).is_ok());
        assert!(authorize(&database, &[]).is_ok());
        assert!(authorize(&database, &[target("missing", "127.0.0.1")]).is_err());
        // 同一 id 换成别的地址同样拒绝。
        assert!(authorize(&database, &[target("a", "1.1.1.1")]).is_err());

        // 还没有配置时不允许探测任何目标。
        let empty = Database::open(directory.path().join("empty.db")).unwrap();
        assert!(authorize(&empty, &[target("a", "127.0.0.1")]).is_err());
        // 配置损坏时给出明确错误而不是放行。
        empty.save_config("{").unwrap();
        assert_eq!(
            authorize(&empty, &[target("a", "127.0.0.1")])
                .unwrap_err()
                .code,
            "invalid_input"
        );
    }

    #[test]
    fn probes_in_rounds_and_drains_on_stop() {
        let directory = tempdir().unwrap();
        let database = Arc::new(Database::open(directory.path().join("pingledger.db")).unwrap());
        let monitor = Monitor::new();
        let outcomes: Arc<StdMutex<Vec<ProbeOutcome>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink_outcomes = Arc::clone(&outcomes);
        let sink: Sink = Arc::new(move |outcome| {
            lock(&sink_outcomes).push(outcome);
        });

        monitor.launch_with(
            sink,
            Arc::clone(&database),
            Arc::new(AtomicBool::new(false)),
            250,
            1_000,
            vec![target("a", "127.0.0.1"), target("b", "::1")],
            0,
            None,
            true,
            reply_probe,
            noop_finished(),
        );

        let samples = wait_for_rows(&database, "a", 2);
        assert!(samples.len() >= 2, "第一轮探测应写入样本");
        // 停止后工作线程退出，不会再有新的探测。
        if let Some(worker) = monitor.take_worker() {
            worker.join().unwrap();
        }
        let settled = database.history("a", 0).unwrap().len();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(database.history("a", 0).unwrap().len(), settled);

        let outcomes = lock(&outcomes);
        assert!(outcomes.iter().all(|outcome| outcome.error.is_none()));
        assert!(outcomes.iter().any(|outcome| outcome.id == "b"));
        assert_eq!(
            outcomes.first().unwrap().sample.as_ref().unwrap().status,
            ProbeStatus::Reply
        );
    }

    #[cfg(windows)]
    #[test]
    fn probes_localhost_with_the_real_ping_process() {
        let directory = tempdir().unwrap();
        let database = Arc::new(Database::open(directory.path().join("pingledger.db")).unwrap());
        let monitor = Monitor::new();
        let outcomes: Arc<StdMutex<Vec<ProbeOutcome>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink_outcomes = Arc::clone(&outcomes);
        let sink: Sink = Arc::new(move |outcome| {
            lock(&sink_outcomes).push(outcome);
        });

        monitor.launch_with(
            sink,
            Arc::clone(&database),
            Arc::new(AtomicBool::new(false)),
            250,
            1_000,
            vec![target("loopback", "127.0.0.1")],
            0,
            None,
            true,
            icmp::probe,
            noop_finished(),
        );

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut samples = Vec::new();
        while Instant::now() < deadline {
            samples = database.history("loopback", 0).unwrap();
            if !samples.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(worker) = monitor.take_worker() {
            worker.join().unwrap();
        }

        assert!(!samples.is_empty(), "本机回环应产生真实回包样本");
        assert_eq!(samples[0].status, ProbeStatus::Reply);
        assert!(samples[0].ms.is_some());
    }

    #[test]
    fn reports_probe_failures_without_storing_samples() {
        let directory = tempdir().unwrap();
        let database = Arc::new(Database::open(directory.path().join("pingledger.db")).unwrap());
        let monitor = Monitor::new();
        let outcomes: Arc<StdMutex<Vec<ProbeOutcome>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink_outcomes = Arc::clone(&outcomes);
        let sink: Sink = Arc::new(move |outcome| {
            lock(&sink_outcomes).push(outcome);
        });

        fn failing_probe(
            _: &str,
            _: u32,
            _: &AtomicBool,
        ) -> Result<(ProbeStatus, Option<f64>), CommandError> {
            Err(CommandError::new("dns", "DNS 解析失败：找不到目标主机"))
        }

        monitor.launch_with(
            sink,
            Arc::clone(&database),
            Arc::new(AtomicBool::new(false)),
            250,
            1_000,
            vec![target("a", "no.such.host")],
            0,
            None,
            true,
            failing_probe,
            noop_finished(),
        );

        let deadline = Instant::now() + Duration::from_secs(2);
        while lock(&outcomes).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if let Some(worker) = monitor.take_worker() {
            worker.join().unwrap();
        }

        let outcomes = lock(&outcomes);
        let first = outcomes.first().expect("应收到一条失败结果");
        assert!(first.sample.is_none());
        assert_eq!(first.error.as_ref().unwrap().code, "dns");
        assert!(database.history("a", 0).unwrap().is_empty());
    }

    #[test]
    fn stops_after_the_requested_packets_and_keeps_the_run_open() {
        let directory = tempdir().unwrap();
        let database = Arc::new(Database::open(directory.path().join("pingledger.db")).unwrap());
        let monitor = Monitor::new();
        let finished: Arc<StdMutex<Vec<u64>>> = Arc::new(StdMutex::new(Vec::new()));
        let finished_sink = Arc::clone(&finished);
        let run = database
            .create_run("", now_ms().unwrap(), 250, 1_000, 3, 1)
            .unwrap();

        monitor.launch_with(
            Arc::new(|_| {}),
            Arc::clone(&database),
            Arc::new(AtomicBool::new(false)),
            250,
            1_000,
            vec![target("a", "127.0.0.1")],
            3,
            Some(run),
            true,
            reply_probe,
            Arc::new(move |rounds| lock(&finished_sink).push(rounds)),
        );

        let samples = wait_for_rows(&database, "a", 3);
        if let Some(worker) = monitor.take_worker() {
            worker.join().unwrap();
        }
        assert_eq!(samples.len(), 3);
        assert_eq!(lock(&finished).as_slice(), &[3]);
        // 达到包数只是暂停，结果组保持未结束，等用户点「结束监测」再命名。
        let runs = database.list_runs().unwrap();
        assert_eq!(runs[0].ended_at.is_none(), true);
        assert_eq!(runs[0].name, "");
        assert_eq!(database.run_samples("a", run).unwrap().len(), 3);
        // 达到上限后不再继续探测。
        thread::sleep(Duration::from_millis(300));
        assert_eq!(database.history("a", 0).unwrap().len(), 3);
    }

    #[test]
    fn streams_samples_without_storing_when_persistence_is_off() {
        let directory = tempdir().unwrap();
        let database = Arc::new(Database::open(directory.path().join("pingledger.db")).unwrap());
        let monitor = Monitor::new();
        let outcomes: Arc<StdMutex<Vec<ProbeOutcome>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink_outcomes = Arc::clone(&outcomes);
        let sink: Sink = Arc::new(move |outcome| {
            lock(&sink_outcomes).push(outcome);
        });

        monitor.launch_with(
            sink,
            Arc::clone(&database),
            Arc::new(AtomicBool::new(false)),
            250,
            1_000,
            vec![target("a", "127.0.0.1")],
            2,
            None,
            false,
            reply_probe,
            noop_finished(),
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while lock(&outcomes).len() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if let Some(worker) = monitor.take_worker() {
            worker.join().unwrap();
        }
        let outcomes = lock(&outcomes);
        assert!(outcomes.len() >= 2);
        assert!(outcomes[0].sample.is_some());
        assert!(database.history("a", 0).unwrap().is_empty());
    }
}
