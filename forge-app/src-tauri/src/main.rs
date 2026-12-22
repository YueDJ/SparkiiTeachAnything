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
mod state;
mod verifier;
mod zipmini;

#[cfg(test)]
mod live_tests;

use std::io::Write;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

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
        match TrayIconBuilder::new()
            .icon(icon)
            .tooltip("Sparky Learn Anything")
            .show_menu_on_left_click(false)
            .build(app)
        {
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

    let board = WebviewWindowBuilder::new(app, "board", WebviewUrl::App("board.html".into()))
        .title("Sparky · 黑板")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .skip_taskbar(true)
        .visible(false)
        .resizable(true)
        .inner_size(760.0, 520.0)
        .build();
    match board {
        Ok(_) => {
            commands::place_board(app);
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
        .inner_size(272.0, 200.0)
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
        .inner_size(272.0, 360.0)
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
        .on_window_event(|_window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                commands::cancel_inflight();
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
                    MouseButton::Right => commands::show_sys_menu(app.clone()),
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
