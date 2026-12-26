// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod desk;
mod stage;

use tauri::{Manager, WindowEvent};
use tauri_plugin_window_state::StateFlags;
use tracing_subscriber::EnvFilter;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("LYRICAL_LOG")
                .unwrap_or_else(|_| EnvFilter::new("warn,lyrical=info,lyrical_core=info")),
        )
        .init();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .with_denylist(&["stage"])
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::overview,
            commands::tracks,
            commands::track,
            commands::lyrics,
            commands::cover,
            commands::excerpt,
            commands::choose_folder,
            commands::remove_folder,
            commands::scan,
            commands::show_file,
            commands::prefer,
            commands::pause,
            commands::prepare_lyrics,
            commands::save_lyrics,
            commands::retime,
            commands::sources,
            commands::choose_source,
            commands::start_set,
            commands::end_set,
            commands::set_look,
            commands::displays,
            commands::open_stage,
            commands::close_stage,
        ])
        .setup(|app| {
            let desk = desk::Desk::open(app.handle())?;
            app.manage(desk);
            Ok(())
        })
        .on_window_event(|window, event| {
            // The stage makes no sense without the window that controls it.
            if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
            if window.label() == "stage" && matches!(event, WindowEvent::Destroyed) {
                stage::closed(window.app_handle());
            }
        })
        .run(tauri::generate_context!())
        .expect("the app can start");
}
