//! Saving release files. Separate commands and keys from APK downloads and installation.
#[cfg(target_os = "android")]
use super::downloads::validate_envelope;
use super::{downloads::AttemptRequest, Reply, SessionState};
use yezi_core::services::{ExportSnapshot, StartExport};

#[cfg(target_os = "android")]
fn notify(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(view) = app.get_webview_window("main") {
        let _ = view.eval("window.dispatchEvent(new Event('yezi://exports-changed'))");
    }
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn file_exports(session: SessionState<'_>) -> Reply<ExportSnapshot> {
    session.platform().require_exports()?;
    session.running().await?.file_exports().await
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn start_file_export(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: StartExport,
) -> Reply<ExportSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_exports()?;
    let core = session.running().await?;
    #[cfg(target_os = "android")]
    let changed = move || notify(&app);
    #[cfg(not(target_os = "android"))]
    let changed = || {};
    core.start_file_export(request, changed).await
}

/// Stops a download or drops a file that was not saved yet.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn cancel_file_export(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: AttemptRequest,
) -> Reply<ExportSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_exports()?;
    let core = session.running().await?;
    let snapshot = core.cancel_file_export(request.attempt_id).await?;
    #[cfg(target_os = "android")]
    notify(&app);
    Ok(snapshot)
}

/// Stops one save. The downloaded file stays and can be saved again.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn stop_saving_export(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: AttemptRequest,
) -> Reply<ExportSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_exports()?;
    let id = request.attempt_id;
    let core = session.running().await?;
    let (_save, snapshot) = core.stop_saving_export(id.clone()).await?;
    // The core stops a save that has not reached the bridge. The number names the one that has.
    #[cfg(target_os = "android")]
    if let Some(save) = _save {
        let args = serde_json::json!({ "attemptId": id, "save": save });
        let stop = crate::device::invoke(&app, "cancelExport", args);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), stop).await;
    }
    Ok(snapshot)
}

/// Opens the system document picker for a downloaded file and reports what was written.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn save_file_export(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: AttemptRequest,
) -> Reply<ExportSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_exports()?;
    let core = session.running().await?;
    #[cfg(target_os = "android")]
    let (write, changed) = {
        let bridge = app.clone();
        (
            move |file: yezi_core::services::ExportFile| async move {
                let args = serde_json::json!({
                    "attemptId": file.attempt_id, "fileName": file.file_name,
                    "bytes": file.bytes, "save": file.save
                });
                // The user may take any time to choose a place, so only the bridge ends this call.
                let reply = crate::device::invoke(&bridge, "saveExport", args).await?;
                serde_json::from_value(reply).ok()
            },
            move || notify(&app),
        )
    };
    #[cfg(not(target_os = "android"))]
    let (write, changed) = (|_| async { None }, || {});
    core.save_file_export(request.attempt_id, write, changed)
        .await
}

#[cfg(all(test, not(target_os = "android")))]
pub(super) mod tests {
    use super::*;
    use crate::session::{downloads, Session};
    use serde_json::{from_value, json};
    use yezi_core::services::SaveReceipt;

    pub(in crate::session) async fn follow_the_capability(session: &Session, allowed: bool) {
        let id = "b".repeat(32);
        let start = json!({"appId":"fixture/both","fileKey":"a".repeat(64),"attemptId":id});
        let attempt = || from_value::<AttemptRequest>(json!({ "attemptId": id })).unwrap();
        let replies = [
            file_exports(session).await.map(|_| ()),
            start_file_export(session, from_value(start).unwrap())
                .await
                .map(|_| ()),
            cancel_file_export(session, attempt()).await.map(|_| ()),
            stop_saving_export(session, attempt()).await.map(|_| ()),
            save_file_export(session, attempt()).await.map(|_| ()),
        ];
        if allowed {
            // Nothing was listed, so there is no file this request could name.
            assert_eq!(
                replies,
                [
                    Ok(()),
                    Err("file_changed"),
                    Ok(()),
                    Ok(()),
                    Err("file_changed")
                ]
            );
        } else {
            assert_eq!(replies, [Err("unsupported"); 5]);
        }
    }

    #[test]
    fn requests_and_receipts_reject_paths_urls_and_unknown_outcomes() {
        let id = "a".repeat(32);
        let start = json!({"appId":"o/r","fileKey":"b".repeat(64),"attemptId":id});
        assert!(from_value::<StartExport>(start.clone()).is_ok());
        for key in ["url", "path", "uri", "fileName", "sha256", "selectionKey"] {
            let mut forged = start.clone();
            forged[key] = json!("forged");
            assert!(from_value::<StartExport>(forged).is_err());
            assert!(from_value::<AttemptRequest>(json!({"attemptId":id,(key):"forged"})).is_err());
            assert!(!downloads::only_request(
                &json!({"request":start,(key):"forged"})
            ));
        }
        for outcome in ["cancelled", "unwritable", "no_space", "unavailable"] {
            assert!(from_value::<SaveReceipt>(json!({ "outcome": outcome })).is_ok());
        }
        for reply in [
            json!({}),
            json!({"outcome":"saved"}),
            json!({"outcome":"done"}),
        ] {
            assert!(from_value::<SaveReceipt>(reply).is_err());
        }
        // An export key cannot select an APK.
        assert!(from_value::<yezi_core::services::StartApk>(start).is_err());
    }
}
