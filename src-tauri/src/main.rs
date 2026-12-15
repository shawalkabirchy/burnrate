#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod credentials;
mod engine;
mod feed;
mod forecast;
mod live;
mod plan_fit;
mod projects;
mod resume;
mod startup;
mod store;
mod tray;
#[cfg(not(feature = "store"))]
mod updates;
mod usage;

use engine::{Shared, Snapshot};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewWindow, WindowEvent};

/// Logical window sizes. The visible card is inset 6px inside these to leave room for its shadow.
const PILL: (f64, f64) = (320.0, 72.0);
const PANEL: (f64, f64) = (344.0, 640.0);

#[tauri::command]
fn get_snapshot(state: tauri::State<'_, Shared>) -> Snapshot {
    state.snapshot.lock().unwrap().clone()
}

#[tauri::command]
fn refresh_now(state: tauri::State<'_, Shared>) {
    state.refresh_now();
}

/// Reopen this project's session in a terminal when the limit resets.
#[tauri::command]
fn queue_resume(app: AppHandle, path: String, session_id: Option<String>) -> Result<(), String> {
    engine::set_resume(&app, &path, session_id, true)
}

#[tauri::command]
fn cancel_resume(app: AppHandle, path: String) -> Result<(), String> {
    engine::set_resume(&app, &path, None, false)
}

#[tauri::command]
fn set_expanded(window: WebviewWindow, state: tauri::State<'_, Shared>, expanded: bool) -> Result<(), String> {
    resize_anchored(&window, expanded).map_err(|e| e.to_string())?;
    state.data.lock().unwrap().settings.expanded = expanded;
    state.snapshot.lock().unwrap().expanded = expanded;
    state.persist();
    Ok(())
}

#[tauri::command]
fn hide_widget(window: WebviewWindow) {
    let _ = window.hide();
}

/// Resize between pill and panel, growing away from the nearest screen edges,
/// so a widget parked bottom-right expands up and to the left.
fn resize_anchored(window: &WebviewWindow, expanded: bool) -> tauri::Result<()> {
    let (w, h) = if expanded { PANEL } else { PILL };
    let scale = window.scale_factor()?;
    let pos = window.outer_position()?;
    let size = window.outer_size()?;
    let (new_w, new_h) = ((w * scale).round() as i32, (h * scale).round() as i32);
    let (cur_w, cur_h) = (size.width as i32, size.height as i32);
    let (mut x, mut y) = (pos.x, pos.y);
    if let Some(monitor) = window.current_monitor()? {
        let area = monitor.work_area();
        let (ax, ay) = (area.position.x, area.position.y);
        let (aw, ah) = (area.size.width as i32, area.size.height as i32);
        if pos.x + cur_w / 2 > ax + aw / 2 {
            x = pos.x + cur_w - new_w;
        }
        if pos.y + cur_h / 2 > ay + ah / 2 {
            y = pos.y + cur_h - new_h;
        }
        x = x.clamp(ax, (ax + aw - new_w).max(ax));
        y = y.clamp(ay, (ay + ah - new_h).max(ay));
    }
    window.set_size(LogicalSize::new(w, h))?;
    window.set_position(PhysicalPosition::new(x, y))?;
    Ok(())
}

/// Restore the saved position if it's still on a screen; otherwise park bottom-right.
fn place_initial(window: &WebviewWindow, settings: &store::Settings) -> tauri::Result<()> {
    let (w, h) = if settings.expanded { PANEL } else { PILL };
    window.set_size(LogicalSize::new(w, h))?;
    if let Some((x, y)) = settings.position {
        let on_screen = window.available_monitors()?.iter().any(|m| {
            let a = m.work_area();
            x >= a.position.x - 20
                && y >= a.position.y - 20
                && x < a.position.x + a.size.width as i32 - 60
                && y < a.position.y + a.size.height as i32 - 40
        });
        if on_screen {
            return window.set_position(PhysicalPosition::new(x, y));
        }
    }
    if let Some(monitor) = window.primary_monitor()? {
        let a = monitor.work_area();
        let s = monitor.scale_factor();
        let x = a.position.x + a.size.width as i32 - ((w + 12.0) * s) as i32;
        let y = a.position.y + a.size.height as i32 - ((h + 12.0) * s) as i32;
        window.set_position(PhysicalPosition::new(x, y))?;
    }
    Ok(())
}

fn main() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_notification::init());
    // The Store build is updated by the Microsoft Store and starts through its package's
    // startup task (see startup.rs), so it has neither plugin.
    #[cfg(not(feature = "store"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None));
    builder
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            refresh_now,
            set_expanded,
            hide_widget,
            queue_resume,
            cancel_resume
        ])
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Alt+F4 hides to the tray instead of quitting.
                api.prevent_close();
                let _ = window.hide();
            }
            WindowEvent::Moved(pos) => {
                if let Some(shared) = window.app_handle().try_state::<Shared>() {
                    if let Ok(mut data) = shared.data.lock() {
                        data.settings.position = Some((pos.x, pos.y));
                    }
                }
            }
            _ => {}
        })
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let state_path = data_dir.join("state.json");
            let persisted = store::Persisted::load(&state_path);
            let settings = persisted.settings.clone();

            app.manage(Shared {
                data: Mutex::new(persisted),
                snapshot: Mutex::new(Snapshot::loading(settings.expanded)),
                scanner: Arc::new(Mutex::new(projects::Scanner::default())),
                wake: tokio::sync::Notify::new(),
                force_api: AtomicBool::new(false),
                state_path,
            });

            tray::build(app.handle(), &settings)?;

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_always_on_top(settings.always_on_top);
                let _ = place_initial(&window, &settings);
                let _ = window.show();
            }

            tauri::async_runtime::spawn(engine::run(app.handle().clone()));
            tauri::async_runtime::spawn(engine::watch_live(app.handle().clone()));
            #[cfg(not(feature = "store"))]
            tauri::async_runtime::spawn(updates::run(app.handle().clone()));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Burnrate");
}
