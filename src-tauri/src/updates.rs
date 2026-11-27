//! Self-update from GitHub Releases, using Tauri's updater. Updates are signed, and the
//! app refuses any installer whose signature doesn't match the key built into it.
//!
//! The only network call besides the usage endpoint: a check for `latest.json` on
//! github.com an hour after start and then daily. It can be turned off from the tray.
//! (Not sooner: contacting a download server right after start is a common malware
//! pattern, and Defender's machine-learning model flagged 0.2.0 and 0.2.1 as a trojan.)

use crate::engine::Shared;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::{Updater, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(3600);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

pub async fn run(app: AppHandle) {
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        if app.state::<Shared>().data.lock().unwrap().settings.check_updates {
            check(&app, false).await;
        }
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

/// Look for a newer version. `manual` is a click on "Check for updates" in the tray.
pub async fn check(app: &AppHandle, manual: bool) {
    let found = match updater(app) {
        Ok(u) => u.check().await.map(|u| u.map(|u| u.version)).map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    match found {
        Ok(Some(version)) => {
            crate::tray::set_update_available(app, Some(&version));
            let shared = app.state::<Shared>();
            let first_time = {
                let mut p = shared.data.lock().unwrap();
                let new = p.notified_update.as_deref() != Some(version.as_str());
                if new {
                    p.notified_update = Some(version.clone());
                }
                new
            };
            if first_time {
                shared.persist();
            }
            if first_time || manual {
                notify(app, &format!("Burnrate {version} is available"), "Choose \"Update and restart\" in the tray menu.");
            }
        }
        Ok(None) => {
            crate::tray::set_update_available(app, None);
            if manual {
                notify(app, "Burnrate is up to date", &format!("You have the latest version, {}.", env!("CARGO_PKG_VERSION")));
            }
        }
        Err(e) => {
            if manual {
                notify(app, "Couldn't check for updates", &e);
            }
        }
    }
}

/// Download and run the new installer. On Windows the app exits while it installs,
/// and the installer starts the new version.
pub async fn install(app: &AppHandle) {
    let result = async {
        let Some(update) = updater(app)?.check().await.map_err(|e| e.to_string())? else {
            return Ok(false);
        };
        update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        Ok::<_, String>(true)
    }
    .await;
    match result {
        Ok(true) => app.restart(),
        Ok(false) => notify(app, "Burnrate is up to date", "There's nothing to install."),
        Err(e) => notify(app, "The update didn't install", &e),
    }
}

fn updater(app: &AppHandle) -> Result<Updater, String> {
    let shared_app = app.clone();
    #[allow(unused_mut)]
    let mut builder = app.updater_builder().on_before_exit(move || {
        // Save state before the installer replaces us.
        shared_app.state::<Shared>().persist();
    });
    // Debug builds can point at a local test feed.
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("BURNRATE_UPDATE_URL") {
        let url = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
        builder = builder.endpoints(vec![url]).map_err(|e| e.to_string())?;
    }
    builder.build().map_err(|e| e.to_string())
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}
