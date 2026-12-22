use std::{sync::Mutex, time::Duration};

use serde::Serialize;
use tauri::{ipc::Channel, AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Default)]
pub(crate) struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Serialize)]
pub(crate) struct UpdateOffer {
    version: String,
    notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub(crate) enum DownloadStatus {
    Downloading { received: usize, total: Option<u64> },
    Verifying,
}

#[tauri::command]
pub(crate) async fn check_ledgerlit_update(
    app: AppHandle,
    pending: State<'_, PendingUpdate>,
) -> Result<Option<UpdateOffer>, String> {
    let mut update = app
        .updater_builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?
        .check()
        .await
        .map_err(|error| format!("Could not check the LedgerLit update server. {error}"))?;
    if let Some(update) = update.as_mut() {
        let url = &update.download_url;
        if url.scheme() != "https"
            || url.host_str() != Some("updates.shihaabtech.in")
            || url.port_or_known_default() != Some(443)
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("The release does not link to the LedgerLit HTTPS download server.".into());
        }
        update.timeout = Some(Duration::from_secs(600));
    }
    let offer = update.as_ref().map(|update| UpdateOffer {
        version: update.version.clone(),
        notes: update.body.clone(),
    });
    *pending.0.lock().map_err(|_| "Update check unavailable.")? = update;
    Ok(offer)
}

#[tauri::command]
pub(crate) async fn install_ledgerlit_update(
    pending: State<'_, PendingUpdate>,
    version: String,
    progress: Channel<DownloadStatus>,
) -> Result<(), String> {
    let update = {
        let mut pending = pending.0.lock().map_err(|_| "Update unavailable.")?;
        if pending.as_ref().map(|update| update.version.as_str()) != Some(version.as_str()) {
            return Err("Check for updates again before installing.".into());
        }
        pending
            .take()
            .ok_or("Check for updates again before installing.")?
    };

    let mut received = 0usize;
    let mut reported = 0usize;
    update
        .download_and_install(
            |bytes, total| {
                received = received.saturating_add(bytes);
                if reported == 0 || received.saturating_sub(reported) >= 128 * 1024 {
                    reported = received;
                    let _ = progress.send(DownloadStatus::Downloading { received, total });
                }
            },
            || {
                let _ = progress.send(DownloadStatus::Verifying);
            },
        )
        .await
        .map_err(|error| format!("The update could not be installed. {error}"))
}
