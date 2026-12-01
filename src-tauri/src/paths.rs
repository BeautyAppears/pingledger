use rusqlite::{backup::Backup, Connection, OpenFlags};
use std::{
    error::Error,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

const DATA_DIR: &str = "data";
const DATABASE_FILE: &str = "pingledger.db";
/// 改名前的便携库文件名：首次以新名字启动时复制成新库，原文件保留。
const PREVIOUS_DATABASE_FILE: &str = "pinglab.db";

/// 便携版：数据库固定放在 exe 同级的 `data` 目录里，整个文件夹拷走就能迁移。
pub(crate) fn database_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join(DATA_DIR).join(DATABASE_FILE)
}

/// 改名前的便携库路径（同目录下的 `pinglab.db`）。
pub(crate) fn previous_database_path(target: &Path) -> PathBuf {
    target.with_file_name(PREVIOUS_DATABASE_FILE)
}

/// 旧版把库放在 `%APPDATA%` 下；改名前的目录是 `org.pinglab.desktop`。
pub(crate) fn legacy_database_paths(app_data_dir: &Path) -> Vec<PathBuf> {
    let mut paths = vec![app_data_dir.join(DATABASE_FILE)];
    if let Some(appdata) = std::env::var_os("APPDATA") {
        paths.push(
            Path::new(&appdata)
                .join("org.pinglab.desktop")
                .join(PREVIOUS_DATABASE_FILE),
        );
    }
    paths
}

/// 把旧库在线备份到便携目录。
///
/// 返回 `Ok(true)` 表示真的复制了，`Ok(false)` 表示无需迁移（目标已存在或根本没有旧库）。
/// 用 SQLite 备份接口而不是直接拷文件，是因为旧库处于 WAL 模式，
/// 只拷主库文件会丢掉还在 `-wal` 里、尚未 checkpoint 的数据。
pub(crate) fn migrate_legacy_database(
    legacy: &Path,
    target: &Path,
) -> Result<bool, Box<dyn Error>> {
    if target.exists() || !legacy.exists() {
        return Ok(false);
    }

    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "数据目录无效"))?;
    std::fs::create_dir_all(parent)?;

    // 先写临时文件再改名：迁移中途失败时不会留下一个半截的正式库。
    let temporary = target.with_extension("db.tmp");
    let _ = std::fs::remove_file(&temporary);

    match copy_database(legacy, &temporary) {
        Ok(()) => {
            std::fs::rename(&temporary, target)?;
            Ok(true)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

fn copy_database(source: &Path, destination: &Path) -> Result<(), Box<dyn Error>> {
    let source = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut destination = Connection::open(destination)?;
    let backup = Backup::new(&source, &mut destination)?;
    backup.run_to_completion(256, Duration::from_millis(5), None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn create_legacy_database(path: &Path, value: &str) -> Connection {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let connection = Connection::open(path).unwrap();
        let _: String = connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .unwrap();
        connection
            .execute_batch(
                "CREATE TABLE settings(id INTEGER PRIMARY KEY, value TEXT);
                 INSERT INTO settings VALUES(1, 'placeholder');",
            )
            .unwrap();
        connection
            .execute("UPDATE settings SET value = ?1 WHERE id = 1", [value])
            .unwrap();
        connection
    }

    #[test]
    fn database_lives_in_data_directory_next_to_executable() {
        assert_eq!(
            database_path(Path::new("/opt/PingLedger")),
            PathBuf::from("/opt/PingLedger/data/pingledger.db")
        );
    }

    #[test]
    fn previous_database_path_points_at_the_renamed_file() {
        let target = PathBuf::from("/opt/PingLedger/data/pingledger.db");
        assert_eq!(
            previous_database_path(&target),
            PathBuf::from("/opt/PingLedger/data/pinglab.db")
        );
    }

    #[test]
    fn legacy_paths_prefer_the_current_app_data_directory() {
        let paths = legacy_database_paths(Path::new("/appdata/org.pingledger.desktop"));
        assert_eq!(
            paths[0],
            PathBuf::from("/appdata/org.pingledger.desktop/pingledger.db")
        );
        // 改名前的目录仍然留在列表里，便于从旧安装迁移。
        if let Some(old) = paths.get(1) {
            assert!(old.ends_with("org.pinglab.desktop/pinglab.db"));
        }
    }

    #[test]
    fn migration_carries_uncheckpointed_wal_rows() {
        let directory = tempdir().unwrap();
        let legacy = directory.path().join("appdata").join("pinglab.db");
        // 保持连接打开、不 checkpoint，模拟旧库还有数据只在 WAL 里。
        let writer = create_legacy_database(&legacy, "portable");
        let target = database_path(directory.path());

        assert!(migrate_legacy_database(&legacy, &target).unwrap());

        let copy = Connection::open(&target).unwrap();
        let value: String = copy
            .query_row("SELECT value FROM settings WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(value, "portable");
        drop(writer);
    }

    #[test]
    fn migration_keeps_existing_portable_database() {
        let directory = tempdir().unwrap();
        let legacy = directory.path().join("appdata").join("pinglab.db");
        let _writer = create_legacy_database(&legacy, "legacy");
        let target = database_path(directory.path());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"keep").unwrap();

        assert!(!migrate_legacy_database(&legacy, &target).unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn migration_is_skipped_without_legacy_database() {
        let directory = tempdir().unwrap();
        let target = database_path(directory.path());

        assert!(!migrate_legacy_database(&directory.path().join("missing.db"), &target).unwrap());
        assert!(!target.exists());
    }
}
