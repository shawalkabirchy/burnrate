//! Tray icon: a live ring showing the 5-hour window, plus a small menu.

use crate::engine::{Shared, Snapshot};
use crate::store::Settings;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

const TRAY_ID: &str = "burnrate";

pub fn build(app: &AppHandle, settings: &Settings) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "Show / hide widget", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?;
    let on_top = CheckMenuItem::with_id(app, "on_top", "Always on top", true, settings.always_on_top, None::<&str>)?;
    let alerts = CheckMenuItem::with_id(app, "alerts", "Limit notifications", true, settings.alerts, None::<&str>)?;
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart_on, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Burnrate", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&toggle, &refresh, &sep1, &on_top, &alerts, &autostart, &sep2, &quit])?;

    let (on_top_item, alerts_item, autostart_item) = (on_top.clone(), alerts.clone(), autostart.clone());
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(ring_icon(None))
        .tooltip("Burnrate: loading…")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "toggle" => toggle_window(app),
            "refresh" => app.state::<Shared>().wake.notify_one(),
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
            "autostart" => {
                let want = autostart_item.is_checked().unwrap_or(false);
                let launcher = app.autolaunch();
                let _ = if want { launcher.enable() } else { launcher.disable() };
                let _ = autostart_item.set_checked(launcher.is_enabled().unwrap_or(false));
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
