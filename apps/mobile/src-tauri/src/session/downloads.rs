use super::{Reply, SessionState};
use yezi_core::services::{ApkSnapshot, StartApk};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AttemptRequest {
    pub(super) attempt_id: String,
}

// Tauri deserializes named arguments separately and ignores extra siblings.
pub(super) fn only_request(body: &serde_json::Value) -> bool {
    body.as_object()
        .is_some_and(|args| args.len() == 1 && args.contains_key("request"))
}

#[cfg(target_os = "android")]
pub(super) fn validate_envelope(envelope: &tauri::ipc::Request<'_>) -> Reply<()> {
    match envelope.body() {
        tauri::ipc::InvokeBody::Json(body) if only_request(body) => Ok(()),
        _ => Err("invalid_request"),
    }
}

#[cfg(target_os = "android")]
pub(super) fn dispatch(app: &tauri::AppHandle, event: &str) {
    use tauri::Manager;
    if let Some(view) = app.get_webview_window("main") {
        let _ = view.eval(format!("window.dispatchEvent(new Event('{event}'))"));
    }
}

#[cfg(target_os = "android")]
pub(super) fn notify(app: &tauri::AppHandle) {
    dispatch(app, "yezi://downloads-changed");
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn apk_downloads(session: SessionState<'_>) -> Reply<ApkSnapshot> {
    session.platform().require_apk()?;
    session.running().await?.apk_downloads().await
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn cancel_apk_download(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: AttemptRequest,
) -> Reply<ApkSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_apk()?;
    let snapshot = session
        .running()
        .await?
        .cancel_apk_download(request.attempt_id)
        .await?;
    #[cfg(target_os = "android")]
    notify(&app);
    Ok(snapshot)
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn start_apk_download(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] envelope: tauri::ipc::Request<'_>,
    session: SessionState<'_>,
    request: StartApk,
) -> Reply<ApkSnapshot> {
    #[cfg(target_os = "android")]
    validate_envelope(&envelope)?;
    session.platform().require_apk()?;
    let core = session.running().await?;
    #[cfg(target_os = "android")]
    let (device, inspect, changed) = {
        let reader = app.clone();
        (
            crate::device::device_info(app.clone())
                .await
                .ok_or("device_unknown")?,
            move |id| crate::device::inspect(reader, id),
            move || notify(&app),
        )
    };
    #[cfg(not(target_os = "android"))]
    let (device, inspect, changed) = (Default::default(), |_| async { None }, || {});
    core.start_apk_download(request, device, inspect, changed)
        .await
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::Session;
    use serde_json::{from_value, json, to_value};

    #[tokio::test]
    async fn private_download_commands_deny_external_inputs_and_unbound_requests() {
        let dir = tempfile::tempdir().unwrap();
        let paths = (dir.path().to_owned(), dir.path().join("cache"));
        let session = Session::default();
        assert!(apk_downloads(&session).await.is_err());
        session.open(move || Ok(paths), || {}).await.unwrap();
        let id = "a".repeat(32);
        let request = json!({"appId":"owner/repo", "selectionKey":"b".repeat(64), "attemptId":id});
        assert!(only_request(&json!({"request": request})));
        assert!(only_request(&json!({"request": {"attemptId": id}})));
        for key in ["url", "path", "sha256", "fileName", "attempt_id"] {
            for body in [request.clone(), json!({"attemptId":id})] {
                assert!(!only_request(&json!({"request":body,(key):"forged"})));
            }
            let mut forged = request.clone();
            forged[key] = json!("forged");
            assert!(from_value::<StartApk>(forged).is_err());
            assert!(from_value::<AttemptRequest>(json!({"attemptId":id,(key):"forged"})).is_err());
        }
        let start = start_apk_download(&session, from_value(request).unwrap())
            .await
            .unwrap_err();
        assert_eq!(start, "device_unknown");
        assert!(cancel_apk_download(
            &session,
            AttemptRequest {
                attempt_id: "../escape".into()
            }
        )
        .await
        .is_err());
        let snapshot = apk_downloads(&session).await.unwrap();
        assert_eq!(to_value(snapshot).unwrap()["tasks"], json!([]));
        assert!(session.shutdown().await);
        assert!(apk_downloads(&session).await.is_err());
    }
}
