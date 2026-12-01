use std::{sync::atomic::Ordering, thread, time::Duration};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager,
};

/// 托盘菜单命令，前端监听后执行启动 / 暂停 / 退出。
pub(crate) const TRAY_EVENT: &str = "tray-command";

pub(crate) fn setup(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
    let start = MenuItem::with_id(app, "start", "开始监测", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "暂停监测", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出 PingLedger", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &start, &pause, &separator, &quit])?;

    // 默认窗口图标借用了 AppHandle，托盘需要持有自己的副本。
    let icon = match app.default_window_icon() {
        Some(icon) => Image::new_owned(icon.rgba().to_vec(), icon.width(), icon.height()),
        None => fallback_icon(),
    };

    TrayIconBuilder::with_id("main")
        .tooltip("PingLedger")
        .icon(icon)
        .menu(&menu)
        .on_menu_event(|app, event| handle_menu(app, event.id.as_ref()))
        .build(app)?;
    Ok(())
}

fn handle_menu(app: &AppHandle, command: &str) {
    match command {
        "show" => show_main_window(app),
        // 启停都由前端执行：它持有目标列表和参数校验，Rust 只负责把窗口带出来。
        "start" | "pause" => {
            show_main_window(app);
            let _ = app.emit(TRAY_EVENT, command);
        }
        "quit" => {
            show_main_window(app);
            let _ = app.emit(TRAY_EVENT, "quit");
            // 前端没来得及响应时兜底退出，避免托盘应用关不掉。
            let handle = app.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(3));
                if !crate::EXIT_DONE.load(Ordering::Acquire) {
                    handle.exit(0);
                }
            });
        }
        _ => {}
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// 没有配置应用图标时的兜底：一个 32×32 的蓝色圆点，保证托盘仍然可见、可点。
fn fallback_icon() -> Image<'static> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0_u8; (SIZE * SIZE * 4) as usize];
    let center = (SIZE as f32 - 1.0) / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            if dx * dx + dy * dy <= 14.0 * 14.0 {
                let index = ((y * SIZE + x) * 4) as usize;
                rgba[index] = 0x19;
                rgba[index + 1] = 0x53;
                rgba[index + 2] = 0xb1;
                rgba[index + 3] = 0xff;
            }
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}
