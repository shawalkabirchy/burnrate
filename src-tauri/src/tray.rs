//! Tray icon: a live ring showing the 5-hour window, plus a small menu.

use crate::engine::{Shared, Snapshot};
use crate::store::Settings;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const TRAY_ID: &str = "burnrate";

/// Menu items whose state changes from outside the menu.
pub struct TrayItems {
    live: CheckMenuItem<Wry>,
    #[cfg(not(feature = "store"))]
    update: MenuItem<Wry>,
    /// A newer version is waiting: the update item installs it instead of checking.
    #[cfg(not(feature = "store"))]
    update_ready: std::sync::atomic::AtomicBool,
}

pub fn set_live_checked(app: &AppHandle, on: bool) {
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items.live.set_checked(on);
    }
}

#[cfg(not(feature = "store"))]
pub fn set_update_available(app: &AppHandle, version: Option<&str>) {
    if let Some(items) = app.try_state::<TrayItems>() {
        items.update_ready.store(version.is_some(), std::sync::atomic::Ordering::SeqCst);
        let _ = items.update.set_text(match version {
            Some(v) => format!("Update to {v} and restart"),
            None => "Check for updates".to_owned(),
        });
    }
}

pub fn build(app: &AppHandle, settings: &Settings) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "Show / hide widget", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?;
    let on_top = CheckMenuItem::with_id(app, "on_top", "Always on top", true, settings.always_on_top, None::<&str>)?;
    let alerts = CheckMenuItem::with_id(app, "alerts", "Limit notifications", true, settings.alerts, None::<&str>)?;
    let show_account =
        CheckMenuItem::with_id(app, "show_account", "Show account email", true, settings.show_account, None::<&str>)?;
    let live = CheckMenuItem::with_id(app, "live_feed", "Live feed from Claude Code", true, settings.live_feed, None::<&str>)?;
    let autostart_on = crate::startup::is_enabled(app);
    let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart_on, None::<&str>)?;
    let auto_update = CheckMenuItem::with_id(app, "auto_update", "Check for updates daily", true, settings.check_updates, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "Check for updates", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Burnrate", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    // The Store build has no update items: the Microsoft Store updates it.
    let menu = if cfg!(feature = "store") {
        Menu::with_items(app, &[&toggle, &refresh, &sep1, &live, &on_top, &alerts, &show_account, &autostart, &sep3, &quit])?
    } else {
        Menu::with_items(
            app,
            &[&toggle, &refresh, &sep1, &live, &on_top, &alerts, &show_account, &autostart, &sep2, &auto_update, &update, &sep3, &quit],
        )?
    };
    #[cfg(debug_assertions)]
    menu.append(&MenuItem::with_id(app, "test_reopen", "Test: reopen top project now", true, None::<&str>)?)?;
    #[cfg(not(feature = "store"))]
    app.manage(TrayItems { live: live.clone(), update, update_ready: Default::default() });
    #[cfg(feature = "store")]
    app.manage(TrayItems { live: live.clone() });

    let (on_top_item, alerts_item, autostart_item, live_item, auto_update_item, account_item) =
        (on_top.clone(), alerts.clone(), autostart.clone(), live, auto_update.clone(), show_account.clone());
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(ring_icon(None))
        .tooltip("Burnrate: loading…")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "toggle" => toggle_window(app),
            "refresh" => app.state::<Shared>().refresh_now(),
            "live_feed" => {
                let want = live_item.is_checked().unwrap_or(false);
                let result = if want { crate::feed::enable() } else { crate::feed::disable() };
                match result {
                    Ok(()) => {
                        crate::feed::set_enabled(app, want);
                        if want {
                            notify(app, "Live feed is on", "Your limits now update after every Claude Code reply.");
                        }
                    }
                    Err(e) => {
                        crate::feed::set_enabled(app, !want);
                        notify(app, "Couldn't change the live feed", &e);
                    }
                }
                app.state::<Shared>().wake.notify_one();
            }
            "on_top" => {
                let on = on_top_item.is_checked().unwrap_or(true);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_always_on_top(on);
                }
                update_settings(app, |s| s.always_on_top = on);
            }
            "alerts" => {
                let on = alerts_item.is_checked().unwrap_or(true);
                update_settings(app, |s| s.alerts = on);
            }
            "show_account" => {
                let on = account_item.is_checked().unwrap_or(true);
                update_settings(app, |s| s.show_account = on);
                app.state::<Shared>().wake.notify_one();
            }
            "autostart" => {
                let want = autostart_item.is_checked().unwrap_or(false);
                let (app, item) = (app.clone(), autostart_item.clone());
                // The Store build waits on Windows here: keep it off the UI thread.
                std::thread::spawn(move || {
                    let _ = item.set_checked(crate::startup::set(&app, want));
                });
            }
            "auto_update" => {
                let on = auto_update_item.is_checked().unwrap_or(true);
                update_settings(app, |s| s.check_updates = on);
            }
            #[cfg(not(feature = "store"))]
            "update" => {
                let ready = app.state::<TrayItems>().update_ready.load(std::sync::atomic::Ordering::SeqCst);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if ready {
                        crate::updates::install(&app).await;
                    } else {
                        crate::updates::check(&app, true).await;
                    }
                });
            }
            #[cfg(debug_assertions)]
            "test_reopen" => {
                let snap = app.state::<Shared>().snapshot.lock().unwrap().clone();
                let projects = snap.projects.five_hour.iter().chain(&snap.projects.today).chain(&snap.projects.week);
                match projects.into_iter().find(|r| !r.path.is_empty()) {
                    Some(r) => {
                        if let Err(e) = crate::resume::launch(std::path::Path::new(&r.path), r.session_id.as_deref()) {
                            notify(app, "Couldn't reopen", &e.to_string());
                        }
                    }
                    None => notify(app, "Nothing to reopen", "No recent Claude Code project found."),
                }
            }
            "quit" => {
                app.state::<Shared>().persist();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                toggle_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    let _ = app.notification().builder().title(title).body(body).show();
}

fn update_settings(app: &AppHandle, f: impl FnOnce(&mut Settings)) {
    let shared = app.state::<Shared>();
    f(&mut shared.data.lock().unwrap().settings);
    shared.persist();
}

pub fn toggle_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

pub fn update(app: &AppHandle, snap: &Snapshot) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let has_data = snap.five_hour.is_some() || snap.seven_day.is_some();
    let five = snap.five_hour.as_ref().map(|w| w.pct).unwrap_or(0.0);
    let _ = tray.set_icon(Some(ring_icon(has_data.then_some(five))));

    let now = crate::engine::now_ms();
    let mut tip = String::from("Burnrate");
    if has_data {
        match snap.five_hour.as_ref().and_then(|w| w.reset_ms.map(|r| (w.pct, r))) {
            Some((pct, reset)) => tip += &format!("\n5-hour: {:.0}% · resets in {}", pct, crate::alerts::fmt_duration(reset - now)),
            None => tip += "\n5-hour: no active window",
        }
        if let Some(w) = &snap.seven_day {
            tip += &format!("\nWeekly: {:.0}%", w.pct);
        }
        if snap.status == "stale" {
            tip += " (offline)";
        }
    } else if let Some(m) = &snap.message {
        tip += "\n";
        tip += m.chars().take(90).collect::<String>().as_str();
    }
    let _ = tray.set_tooltip(Some(tip));
}

/// 32x32 anti-aliased ring, filled clockwise from 12 o'clock. Grey when there's no data.
pub fn ring_icon(pct: Option<f64>) -> Image<'static> {
    const S: u32 = 32;
    let mut px = vec![0u8; (S * S * 4) as usize];
    let center = (S as f64 - 1.0) / 2.0;
    let (r_out, r_in) = (15.5, 9.0);
    let fill: [u8; 3] = match pct {
        Some(p) if p >= 85.0 => [239, 68, 68],
        Some(p) if p >= 60.0 => [245, 158, 11],
        Some(_) => [52, 211, 153],
        None => [150, 150, 160],
    };
    let frac = pct.map(|p| (p / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
    for y in 0..S {
        for x in 0..S {
            let (dx, dy) = (x as f64 - center, y as f64 - center);
            let r = (dx * dx + dy * dy).sqrt();
            let coverage = (r_out - r + 0.5).clamp(0.0, 1.0) * (r - r_in + 0.5).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let mut angle = dx.atan2(-dy) / std::f64::consts::TAU;
            if angle < 0.0 {
                angle += 1.0;
            }
            let (rgb, alpha) = if pct.is_some() && angle <= frac { (fill, 255.0) } else { ([150, 150, 160], 140.0) };
            let i = ((y * S + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&rgb);
            px[i + 3] = (alpha * coverage) as u8;
        }
    }
    Image::new_owned(px, S, S)
}
