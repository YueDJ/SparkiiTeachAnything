#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod agent;
mod agent_flow;
mod artboard;
mod cancel;
mod coach;
mod commands;
mod llm;
mod platform;
mod report;
mod research;
mod state;
mod verifier;
mod zipmini;

#[cfg(test)]
mod live_tests;

use std::io::Write;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

pub const TRAY_ID: &str = "sparky-tray";

fn mark(s: &str) {
    let p = std::env::temp_dir().join("forge-startup.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S"), s);
    }
}

/// 窗口与托盘都在主线程队列里创建：让事件循环先转起来，
/// 避免在 RuntimeRunEvent::Ready 的回调栈内同步等待 WebView2 控制器回调。
fn build_windows(app: &tauri::AppHandle) {
    mark("build_windows entered");
    if let Some(icon) = app.default_window_icon().cloned() {
        let tray_menu = (|| -> tauri::Result<Menu<tauri::Wry>> {
            let open_item = MenuItem::with_id(app, "tray_open", "打开课堂", true, None::<&str>)?;
            let resume_item = MenuItem::with_id(app, "tray_resume", "继续上次", true, None::<&str>)?;
            let newdir_item = MenuItem::with_id(app, "tray_newdir", "新建方向…", true, None::<&str>)?;
            let logs_item = MenuItem::with_id(app, "tray_logs", "学习记录", true, None::<&str>)?;
            let notebook_item = MenuItem::with_id(app, "tray_notebook", "错因本", true, None::<&str>)?;
            let report_item = MenuItem::with_id(app, "tray_report", "学习报告", true, None::<&str>)?;
            let settings_item = MenuItem::with_id(app, "tray_settings", "设置…", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let quit_label = ["退出", " Sparky"].concat();
            let quit_item = MenuItem::with_id(app, "tray_quit", quit_label.as_str(), true, None::<&str>)?;
            Menu::with_items(app, &[&open_item, &resume_item, &newdir_item, &sep, &logs_item, &notebook_item, &report_item, &settings_item, &sep2, &quit_item])
        })();
        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .icon(icon)
            .tooltip("Sparky Learn Anything")
            .show_menu_on_left_click(false);
        match tray_menu {
            Ok(menu) => {
                builder = builder.menu(&menu).on_menu_event(|app, event| {
                    if event.id() == "tray_quit" {
                        commands::quit(app.clone());
                    } else if event.id() == "tray_open" || event.id() == "tray_resume" {
                        commands::wake_pet(app.clone());
                        commands::open_board(app.clone());
                    } else if event.id() == "tray_newdir" {
                        commands::wake_pet(app.clone());
                        commands::new_direction(app.clone());
                    } else if event.id() == "tray_logs" || event.id() == "tray_notebook" || event.id() == "tray_report" {
                        commands::wake_pet(app.clone());
                        commands::show_log_view(app.clone());
                    } else if event.id() == "tray_settings" {
                        commands::wake_pet(app.clone());
                        commands::show_providers(app.clone());
                    } else if event.id() == "tray_menu" {
                        commands::show_sys_menu(app.clone());
                    }
                });
            }
            Err(e) => mark(&format!("tray menu failed: {}", e)),
        }
        match builder.build(app) {
            Ok(_) => mark("tray ready"),
            Err(e) => mark(&format!("tray failed: {}", e)),
        }
    } else {
        mark("tray icon unavailable");
    }
    let (rx, by) = match app.primary_monitor() {
        Ok(Some(m)) => {
            let s = m.size();
            let p = m.position();
            (p.x + s.width as i32, p.y + s.height as i32)
        }
        _ => (1920, 1080),
    };

    let pet = WebviewWindowBuilder::new(app, "pet", WebviewUrl::App("pet.html".into()))
        .title("Sparky Learn Anything")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(true)
        .resizable(false)
        .inner_size(140.0, 140.0)
        .build();
    match pet {
        Ok(w) => {
            let _ = w.set_position(tauri::PhysicalPosition::new(rx - 190, by - 210));
            mark("pet created");
        }
        Err(e) => mark(&format!("pet failed: {}", e)),
    }

    let saved_board = commands::restore_board_geometry(app);
    let mut board_builder = WebviewWindowBuilder::new(app, "board", WebviewUrl::App("board.html".into()))
        .title("Sparky · 黑板")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .visible(false)
        .resizable(true)
        .min_inner_size(760.0, 600.0);
    board_builder = match saved_board {
        Some(g) => board_builder.inner_size(g.w, g.h),
        None => board_builder.inner_size(commands::BOARD_DEFAULT_WIDTH, commands::BOARD_DEFAULT_HEIGHT),
    };
    match board_builder.build() {
        Ok(w) => {
            if let Some(g) = saved_board {
                let _ = w.set_position(tauri::LogicalPosition::new(g.x, g.y));
            } else {
                commands::place_board(app);
            }
            mark("board created");
        }
        Err(e) => mark(&format!("board failed: {}", e)),
    }

    let pet_menu = WebviewWindowBuilder::new(app, "petMenu", WebviewUrl::App("pet-menu.html".into()))
        .title("Sparky · 会话")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .resizable(false)
        .inner_size(292.0, 200.0)
        .build();
    match pet_menu {
        Ok(_) => mark("pet menu created"),
        Err(e) => mark(&format!("pet menu failed: {}", e)),
    }

    let sys_menu = WebviewWindowBuilder::new(app, "sysMenu", WebviewUrl::App("panel.html".into()))
        .title("Sparky · 系统")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .resizable(false)
        .inner_size(292.0, 360.0)
        .build();
    match sys_menu {
        Ok(_) => mark("sys menu created"),
        Err(e) => mark(&format!("sys menu failed: {}", e)),
    }
}

fn main() {
    mark("main entered");
    tauri::Builder::default()
        .setup(|app| {
            mark("setup entered");
            let app_config = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."));
            let dir = state::resolve_data_dir(app_config);
            std::fs::create_dir_all(dir.join("logs")).ok();
            state::init(dir);
            mark("state initialized");

            let handle = app.handle().clone();
            let queued = handle.clone();
            let _ = queued.run_on_main_thread(move || build_windows(&handle));
            mark("setup returned");
            Ok(())
        })
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::CloseRequested { .. } => {
                    commands::cancel_inflight();
                }
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    if window.label() == "board" {
                        if let (Ok(pos), Ok(size), Ok(scale)) = (
                            window.outer_position(),
                            window.inner_size(),
                            window.scale_factor(),
                        ) {
                            commands::observe_board_window(
                                window.label(),
                                scale,
                                (pos.x, pos.y),
                                (size.width, size.height),
                                window.is_maximized().unwrap_or(false),
                                window.is_minimized().unwrap_or(false),
                            );
                        }
                    }
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|app, event| {
            if let TrayIconEvent::Click {
                button,
                button_state,
                ..
            } = event
            {
                if button_state != MouseButtonState::Up {
                    return;
                }
                match button {
                    MouseButton::Left => {
                        commands::wake_pet(app.clone());
                        commands::open_board(app.clone());
                    }
                    // Right-click opens the native tray context menu (includes 退出).
                    MouseButton::Right => {}
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::clarify,
            commands::create_direction,
            commands::get_round,
            commands::submit_round,
            commands::request_hint,
            commands::request_review,
            commands::regenerate_review,
            commands::generate_report,
            commands::agent_state,
            commands::agent_start,
            commands::agent_plan_feedback,
            commands::agent_plan_view,
            commands::agent_plan_confirm,
            commands::agent_generate_step,
            commands::agent_review_step,
            commands::agent_repair_step,
            commands::agent_revise_page,
            commands::agent_grade,
            commands::agent_hint,
            commands::agent_request_review,
            commands::switch_direction,
            commands::new_direction,
            commands::system,
            commands::set_settings,
            commands::save_provider,
            commands::delete_provider,
            commands::set_active_provider,
            commands::clear_provider_key,
            commands::dismiss_onboarding,
            commands::test_connection,
            commands::rename_direction,
            commands::delete_direction,
            commands::set_item_state,
            commands::rename_misconception,
            commands::remove_misconception,
            commands::restore_misconception,
            commands::redraw_map,
            commands::default_export_path,
            commands::default_import_path,
            commands::export_data,
            commands::import_preview,
            commands::import_data,
            commands::cancel_request,
            commands::show_board,
            commands::open_board,
            commands::hide_board,
            commands::show_log_view,
            commands::show_providers,
            commands::show_pet_menu,
            commands::hide_pet_menu,
            commands::show_sys_menu,
            commands::hide_sys_menu,
            commands::hide_pet,
            commands::wake_pet,
            commands::show_panel,
            commands::hide_panel,
            commands::open_logs,
            commands::resize_board,
            commands::resize_menu,
            commands::ui_error,
            commands::quit
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sparky Learn Anything");
}
