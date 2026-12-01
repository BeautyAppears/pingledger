use std::path::{Path, PathBuf};

const HWND_FILE: &str = "pingledger.hwnd";

#[cfg(windows)]
pub(crate) struct InstanceGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
    hwnd_path: PathBuf,
}

#[cfg(windows)]
unsafe impl Send for InstanceGuard {}

#[cfg(windows)]
unsafe impl Sync for InstanceGuard {}

#[cfg(windows)]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.hwnd_path);
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(not(windows))]
pub(crate) struct InstanceGuard {
    hwnd_path: PathBuf,
}

#[cfg(not(windows))]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.hwnd_path);
    }
}

impl InstanceGuard {
    /// 同数据目录只允许运行一个 PingLedger 实例。
    /// 若已有实例在运行，尝试激活其主窗口并返回 `None`。
    pub(crate) fn acquire(database_path: &Path) -> Option<Self> {
        let hwnd_path = hwnd_file_path(database_path);
        #[cfg(windows)]
        {
            use windows_sys::Win32::{
                Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
                System::Threading::CreateMutexW,
            };

            let name = wide_null(&mutex_name(database_path));
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if handle.is_null() {
                // 创建互斥锁失败时不阻断启动，避免异常系统策略导致完全无法打开。
                return Some(Self { handle, hwnd_path });
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    CloseHandle(handle);
                }
                activate_existing_window(&hwnd_path);
                return None;
            }
            Some(Self { handle, hwnd_path })
        }
        #[cfg(not(windows))]
        {
            Some(Self { hwnd_path })
        }
    }

    pub(crate) fn record_window_handle(&self, hwnd: isize) {
        if let Some(parent) = self.hwnd_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.hwnd_path, hwnd.to_string());
    }

    pub(crate) fn clear_window_handle(&self) {
        let _ = std::fs::remove_file(&self.hwnd_path);
    }
}

fn hwnd_file_path(database_path: &Path) -> PathBuf {
    database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(HWND_FILE)
}

fn mutex_name(database_path: &Path) -> String {
    let normalized = database_path
        .canonicalize()
        .unwrap_or_else(|_| database_path.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase();
    format!("Local\\PingLedger-Instance-{:016x}", fnv1a_64(normalized.as_bytes()))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(windows)]
fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn activate_existing_window(hwnd_path: &Path) {
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            FindWindowW, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindow,
            SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        },
    };

    // 句柄会被系统复用，只校验 IsWindow 可能激活无关窗口；
    // 再核对窗口标题，确保确实是 PingLedger 的主窗口。
    let ours = |hwnd: HWND| -> bool {
        if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
            return false;
        }
        let length = unsafe { GetWindowTextLengthW(hwnd) };
        if length <= 0 {
            return false;
        }
        let mut buffer = vec![0_u16; length as usize + 1];
        let written =
            unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) } as usize;
        written > 0 && String::from_utf16_lossy(&buffer[..written]).contains("PingLedger")
    };

    let from_file = std::fs::read_to_string(hwnd_path)
        .ok()
        .and_then(|raw| raw.trim().parse::<isize>().ok())
        .map(|raw| raw as HWND)
        .filter(|&hwnd| ours(hwnd));

    let hwnd = from_file.or_else(|| {
        let title = wide_null("PingLedger");
        let found = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        ours(found).then_some(found)
    });

    if let Some(hwnd) = hwnd {
        unsafe {
            let cmd = if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            ShowWindow(hwnd, cmd);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutex_name_is_deterministic_and_distinguishes_directories() {
        let a = mutex_name(Path::new(r"D:\PingLedger\data\pingledger.db"));
        let a_upper = mutex_name(Path::new(r"d:\pingledger\DATA\pingledger.db"));
        let b = mutex_name(Path::new(r"D:\Other\data\pingledger.db"));
        assert_eq!(a, a_upper);
        assert_ne!(a, b);
        assert!(a.starts_with("Local\\PingLedger-Instance-"));
    }

    #[cfg(windows)]
    #[test]
    fn second_instance_for_same_database_is_blocked_until_first_drops() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("data").join("pingledger.db");
        let first = InstanceGuard::acquire(&db);
        assert!(first.is_some());
        assert!(InstanceGuard::acquire(&db).is_none());
        drop(first);
        assert!(InstanceGuard::acquire(&db).is_some());
    }
}
