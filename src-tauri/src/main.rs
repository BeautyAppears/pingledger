#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod database;
mod export;
mod icmp;
mod monitor;
mod paths;
mod single_instance;
mod tray;

use database::{Database, RunDetail, RunRecord, WindowStats};
use monitor::{Monitor, MonitorTarget};
use serde::{Deserialize, Serialize};
use single_instance::InstanceGuard;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

/// 退出流程是否已经走完（WAL 已回收）。兜底线程据此决定是否强杀进程。
pub(crate) static EXIT_DONE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize)]
struct CommandError {
    code: &'static str,
    message: String,
}

impl CommandError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProbeStatus {
    Reply,
    Timeout,
    Unreachable,
    LegacyUnknown,
}

impl ProbeStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Reply => "reply",
            Self::Timeout => "timeout",
            Self::Unreachable => "unreachable",
            Self::LegacyUnknown => "legacy_unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Sample {
    ts: i64,
    ms: Option<f64>,
    status: ProbeStatus,
}

pub(crate) struct DatabaseState(pub(crate) Result<Arc<Database>, CommandError>);
struct ShutdownFlag(Arc<AtomicBool>);
struct InstanceState(Option<InstanceGuard>);
struct MonitorState(Monitor);

pub(crate) fn database_handle(app: &AppHandle) -> Result<Arc<Database>, CommandError> {
    app.state::<DatabaseState>().inner().0.clone()
}

async fn with_database<T: Send + 'static>(
    app: AppHandle,
    action: impl FnOnce(&Database) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let database = database_handle(&app)?;
        action(&database)
    })
    .await
    .map_err(|error| CommandError::new("internal", format!("后台任务失败：{error}")))?
}

/// 等待工作线程退出，必须在阻塞线程里做，否则会卡住 UI 事件循环。
async fn join_worker(worker: std::thread::JoinHandle<()>) -> Result<(), CommandError> {
    tauri::async_runtime::spawn_blocking(move || worker.join())
        .await
        .map_err(|error| CommandError::new("internal", format!("等待探测线程失败：{error}")))?
        .map_err(|_| CommandError::new("internal", "探测线程异常退出"))
}

#[tauri::command]
fn begin_shutdown(app: AppHandle) {
    app.state::<ShutdownFlag>().0.store(true, Ordering::Release);
    app.state::<MonitorState>().0.stop_now();
}

#[tauri::command]
async fn load_config(app: AppHandle) -> Result<String, CommandError> {
    with_database(app, Database::load_config).await
}

#[tauri::command]
async fn save_config(app: AppHandle, value: String) -> Result<(), CommandError> {
    with_database(app, move |db| db.save_config(&value)).await
}

#[tauri::command]
async fn load_history(
    app: AppHandle,
    ids: Vec<String>,
    since: i64,
) -> Result<HashMap<String, Vec<Sample>>, CommandError> {
    with_database(app, move |db| db.histories(&ids, since)).await
}

#[tauri::command]
async fn forget_host(app: AppHandle, id: String) -> Result<usize, CommandError> {
    with_database(app, move |db| db.forget_samples(&id)).await
}

#[tauri::command]
async fn prune_orphan_samples(app: AppHandle, ids: Vec<String>) -> Result<usize, CommandError> {
    with_database(app, move |db| db.prune_orphan_samples(&ids)).await
}

/// 行内与表头「重置样本」：清空这些目标的全部历史样本，统计从零开始。
#[tauri::command]
async fn reset_samples(app: AppHandle, ids: Vec<String>) -> Result<usize, CommandError> {
    with_database(app, move |db| {
        let mut deleted = 0;
        for id in &ids {
            deleted += db.forget_samples(id)?;
        }
        Ok(deleted)
    })
    .await
}

#[tauri::command]
async fn list_runs(app: AppHandle) -> Result<Vec<RunRecord>, CommandError> {
    with_database(app, Database::list_runs).await
}

/// 结果列表标注：这些结果组里有多少个目标当前已被取消勾选。
#[tauri::command]
async fn count_unchecked_targets(
    app: AppHandle,
    hosts: Vec<String>,
) -> Result<HashMap<i64, usize>, CommandError> {
    with_database(app, move |db| db.unchecked_target_counts(&hosts)).await
}

#[tauri::command]
async fn delete_run(app: AppHandle, id: i64) -> Result<usize, CommandError> {
    with_database(app, move |db| db.delete_run(id)).await
}

#[tauri::command]
async fn load_run_stats(app: AppHandle, id: i64) -> Result<RunDetail, CommandError> {
    with_database(app, move |db| db.run_stats(id)).await
}

/// 结束结果组：名称为空时用前端本地时间兜底，重复结束不会覆盖已有名称。
#[tauri::command]
async fn finish_run(
    app: AppHandle,
    id: i64,
    fallback_name: String,
) -> Result<RunRecord, CommandError> {
    if !valid_result_name(&fallback_name) {
        return Err(CommandError::new("invalid_input", "结果名称须为 1–60 个字符"));
    }
    with_database(app, move |db| {
        db.finish_run(id, monitor::now_ms()?, fallback_name.trim())?
            .ok_or_else(|| CommandError::new("database", "结果组不存在或已被删除"))
    })
    .await
}

#[tauri::command]
async fn rename_run(app: AppHandle, id: i64, name: String) -> Result<RunRecord, CommandError> {
    if !valid_result_name(&name) {
        return Err(CommandError::new("invalid_input", "结果名称须为 1–60 个字符"));
    }
    with_database(app, move |db| {
        db.rename_run(id, name.trim())?
            .ok_or_else(|| CommandError::new("database", "结果组不存在或已被删除"))
    })
    .await
}

/// 继续监测时把该组最近样本填回表格。
#[tauri::command]
async fn load_run_history(
    app: AppHandle,
    id: i64,
    ids: Vec<String>,
) -> Result<HashMap<String, Vec<Sample>>, CommandError> {
    with_database(app, move |db| db.run_histories(id, &ids)).await
}

/// 继续某个结果组前取它包含的目标，续测只作用于这些目标。
#[tauri::command]
async fn run_targets(app: AppHandle, id: i64) -> Result<Vec<String>, CommandError> {
    with_database(app, move |db| db.run_targets(id)).await
}

/// 结果视图里的行内重置：只清该目标在这个结果组里的样本。
#[tauri::command]
async fn reset_run_samples(app: AppHandle, host: String, run: i64) -> Result<usize, CommandError> {
    with_database(app, move |db| db.reset_run_samples(&host, run)).await
}

fn valid_result_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.chars().count() <= 60
}

/// 实时视图的整体曲线：只回统计和桶点，不把原始样本序列化过 IPC。
#[tauri::command]
async fn load_window_stats(
    app: AppHandle,
    id: String,
    since: i64,
    until: i64,
    run: Option<i64>,
    bucket: Option<i64>,
) -> Result<WindowStats, CommandError> {
    with_database(app, move |db| db.window_stats(&id, since, until, run, bucket)).await
}

/// 把异常目标数同步到托盘提示，窗口隐藏时也能看出当前状态。
#[tauri::command]
fn set_alert_count(app: AppHandle, count: usize) {
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let tooltip = if count == 0 {
        "PingLedger".to_owned()
    } else {
        format!("PingLedger — {count} 个目标异常")
    };
    let _ = tray.set_tooltip(Some(&tooltip));
}

#[tauri::command]
async fn monitor_start(
    app: AppHandle,
    interval: u64,
    timeout: u32,
    targets: Vec<MonitorTarget>,
    packets: u64,
    save: bool,
    run: Option<i64>,
) -> Result<Option<RunRecord>, CommandError> {
    monitor::validate(interval, timeout, &targets, false)?;
    monitor::validate_packets(packets)?;
    let database = database_handle(&app)?;
    let authorized = targets.clone();
    with_database(app.clone(), move |db| monitor::authorize(db, &authorized)).await?;
    // 继续已有结果组时强制持久化；新组仅在开启保存时创建。
    let record = match run {
        Some(id) => Some(
            with_database(app.clone(), move |db| {
                db.resume_run(id, interval, timeout, packets)?
                    .ok_or_else(|| CommandError::new("database", "结果组不存在或已被删除"))
            })
            .await?,
        ),
        None if save => {
            let started = monitor::now_ms()?;
            let count = targets.len();
            Some(
                with_database(app.clone(), move |db| {
                    let id = db.create_run("", started, interval, timeout, packets, count)?;
                    db.get_run(id)?
                        .ok_or_else(|| CommandError::new("database", "无法创建结果组"))
                })
                .await?,
            )
        }
        None => None,
    };
    let run_id = record.as_ref().map(|run| run.id);
    let persist = record.is_some();
    let shutdown = app.state::<ShutdownFlag>().0.clone();
    let monitor = app.state::<MonitorState>().0.clone();
    if let Some(worker) = monitor.take_worker() {
        join_worker(worker).await?;
    }
    monitor.launch(
        app, database, shutdown, interval, timeout, targets, packets, run_id, persist,
    );
    Ok(record)
}

#[tauri::command]
async fn monitor_pause(app: AppHandle) -> Result<(), CommandError> {
    let monitor = app.state::<MonitorState>().0.clone();
    if let Some(worker) = monitor.take_worker() {
        join_worker(worker).await?;
    }
    Ok(())
}

#[tauri::command]
async fn monitor_update(
    app: AppHandle,
    interval: u64,
    timeout: u32,
    targets: Vec<MonitorTarget>,
) -> Result<(), CommandError> {
    monitor::validate(interval, timeout, &targets, true)?;
    let authorized = targets.clone();
    with_database(app.clone(), move |db| monitor::authorize(db, &authorized)).await?;
    app.state::<MonitorState>()
        .0
        .update(interval, timeout, targets);
    Ok(())
}

fn portable_database_path() -> Result<PathBuf, CommandError> {
    let executable = std::env::current_exe()
        .map_err(|error| CommandError::new("database", format!("无法定位程序所在目录：{error}")))?;
    let executable_dir = executable
        .parent()
        .ok_or_else(|| CommandError::new("database", "无法定位程序所在目录"))?;
    Ok(paths::database_path(executable_dir))
}

fn main() {
    let guard = match portable_database_path() {
        Ok(db_path) => match InstanceGuard::acquire(&db_path) {
            Some(guard) => Some(guard),
            None => return,
        },
        Err(_) => None,
    };

    let shutdown = Arc::new(AtomicBool::new(false));
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ShutdownFlag(shutdown))
        .manage(InstanceState(guard))
        .manage(MonitorState(Monitor::new()))
        .setup(|app| {
            app.manage(DatabaseState(open_portable_database(app).map(Arc::new)));
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(hwnd) = window.hwnd() {
                    if let Some(guard) = &app.state::<InstanceState>().0 {
                        guard.record_window_handle(hwnd.0 as isize);
                    }
                }
            }
            tray::setup(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            begin_shutdown,
            load_config,
            save_config,
            load_history,
            forget_host,
            prune_orphan_samples,
            reset_samples,
            list_runs,
            count_unchecked_targets,
            delete_run,
            finish_run,
            rename_run,
            load_run_stats,
            load_run_history,
            run_targets,
            reset_run_samples,
            load_window_stats,
            monitor_start,
            monitor_pause,
            set_alert_count,
            monitor_update,
            export::export_xlsx
        ])
        .build(tauri::generate_context!())
        .expect("PingLedger startup failed");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } if label == "main" => {
            app_handle
                .state::<ShutdownFlag>()
                .0
                .store(true, Ordering::Release);
            app_handle.state::<MonitorState>().0.stop_now();
            // 兜底：防止 WebView2 销毁异常导致后台残留进程持续探测。
            // 给正常退出（回收 WAL）留出时间，退出完成就不再强杀。
            std::thread::spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if EXIT_DONE.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::process::exit(0);
            });
            app_handle.exit(0);
        }
        tauri::RunEvent::Exit => {
            app_handle
                .state::<ShutdownFlag>()
                .0
                .store(true, Ordering::Release);
            app_handle.state::<MonitorState>().0.stop_now();
            if let Ok(db) = &app_handle.state::<DatabaseState>().0 {
                let _ = db.checkpoint_wal();
            }
            if let Some(guard) = &app_handle.state::<InstanceState>().0 {
                guard.clear_window_handle();
            }
            EXIT_DONE.store(true, Ordering::Release);
        }
        _ => {}
    });
}

/// 便携版：数据库放在 exe 同级的 `data` 目录。
/// 首次以新名字启动时，按顺序尝试改名前的便携库和旧版 `%APPDATA%` 库。
fn open_portable_database(app: &tauri::App) -> Result<Database, CommandError> {
    let path = portable_database_path()?;

    // 只有便携目录还没有库时才迁移，避免覆盖用户已经放好的 data/pingledger.db。
    if !path.exists() {
        let mut sources = vec![paths::previous_database_path(&path)];
        if let Ok(app_data_dir) = app.path().app_data_dir() {
            sources.extend(paths::legacy_database_paths(&app_data_dir));
        }
        for source in sources {
            match paths::migrate_legacy_database(&source, &path) {
                Ok(true) => break,
                Ok(false) => continue,
                Err(error) => {
                    return Err(CommandError::new(
                        "database",
                        format!("迁移旧数据库失败：{error}"),
                    ))
                }
            }
        }
    }

    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory).map_err(|error| {
            CommandError::new(
                "database",
                format!(
                    "无法创建数据目录 {}：{error}（便携版需要放在可写目录，例如桌面或 D 盘）",
                    directory.display()
                ),
            )
        })?;
    }

    Database::open(path)
}
