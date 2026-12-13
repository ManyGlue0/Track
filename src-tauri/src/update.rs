//! Updates from GitHub Releases. Each release carries `latest.json` (the
//! newest version, its installer and the installer's signature); Track checks
//! it when asked, verifies the download against the public key in
//! `tauri.conf.json`, and runs the installer, which replaces Track and starts
//! it again. Nothing happens without the user pressing Update.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::Core;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    pub notes: Option<String>,
}

/// The update found by the last check, ready to install.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

/// Asks GitHub for the newest release. None: this is the newest.
pub async fn check(app: &AppHandle, pending: &Pending) -> Result<Option<Available>, String> {
    // The installer can only replace Track once it has exited, so the updater
    // ends the process itself: tidy up first, as Quit would.
    let handle = app.clone();
    let found = app
        .updater_builder()
        .on_before_exit(move || {
            crate::window::save_bounds(&handle);
            if let Some(core) = handle.try_state::<Arc<Core>>() {
                core.ptys.set_shutting_down();
                core.ptys.kill_all();
                mark_updating(&core.data_dir);
            }
            handle.remove_tray_by_id("track");
        })
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| format!("Couldn't check for updates ({e})"))?;
    let available = found.as_ref().map(|u| Available { version: u.version.clone(), notes: u.body.clone() });
    *pending.0.lock().unwrap() = found;
    Ok(available)
}

/// Left by the version that installs an update, for the one the installer
/// starts: the installer passes it the old process's arguments, so a Track
/// that started with Windows (`--autostart`, waiting in the tray) would come
/// back in the tray, as if you had just signed in.
const UPDATING: &str = "updating";
/// A marker older than this is from an update that never restarted Track.
const UPDATING_FRESH: Duration = Duration::from_secs(10 * 60);

fn mark_updating(data_dir: &Path) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = std::fs::write(data_dir.join(UPDATING), now.to_string());
}

/// Whether this start is Track coming back from an update (it then opens in
/// front, however it was started). The marker goes either way.
pub fn just_updated(data_dir: &Path) -> bool {
    let path = data_dir.join(UPDATING);
    let Ok(text) = std::fs::read_to_string(&path) else { return false };
    let _ = std::fs::remove_file(&path);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    text.trim().parse::<u64>().is_ok_and(|at| now.saturating_sub(at) <= UPDATING_FRESH.as_secs())
}

/// Downloads the update found by `check`, verifies it and runs its
/// installer. Progress goes to the UI as `update-progress`. On Windows the
/// installer takes over from here: Track exits and the new version starts.
pub async fn install(app: &AppHandle, pending: &Pending) -> Result<(), String> {
    let Some(update) = pending.0.lock().unwrap().take() else {
        return Err("Check for updates first".into());
    };
    let mut downloaded: u64 = 0;
    let progress = app.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress.emit("update-progress", json!({ "downloaded": downloaded, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| format!("The update didn't install ({e})"))?;
    // Installing ends the shells: what they show is saved first, as on Quit.
    if let Some(core) = app.try_state::<Arc<Core>>().map(|c| c.inner().clone()) {
        let _ = tauri::async_runtime::spawn_blocking(move || core.ptys.flush_output()).await;
    }
    update.install(bytes).map_err(|e| format!("The update didn't install ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_opens_track_once_while_fresh() {
        let dir = std::env::temp_dir().join(format!("track-updating-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!just_updated(&dir));
        mark_updating(&dir);
        assert!(just_updated(&dir));
        assert!(!just_updated(&dir), "the marker is used once");
        std::fs::write(dir.join(UPDATING), "1000").unwrap();
        assert!(!just_updated(&dir), "an old marker doesn't count");
        assert!(!dir.join(UPDATING).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
