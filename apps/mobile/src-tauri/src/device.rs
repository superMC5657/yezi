use std::{future::Future, time::Duration};

pub(crate) use yezi_core::services::AndroidDevice as DeviceInfo;

async fn read<E>(call: impl Future<Output = Result<DeviceInfo, E>>) -> Option<DeviceInfo> {
    let info = tokio::time::timeout(Duration::from_secs(3), call)
        .await
        .ok()?
        .ok()?;
    (!info.system_version.trim().is_empty()
        && !info.abis.is_empty()
        && info.abis.iter().all(|abi| !abi.trim().is_empty()))
    .then_some(info)
}

#[cfg(target_os = "android")]
struct Device(Option<tauri::plugin::PluginHandle<tauri::Wry>>);

#[cfg(target_os = "android")]
pub(crate) async fn invoke(
    app: &tauri::AppHandle,
    command: &'static str,
    args: serde_json::Value,
) -> Option<serde_json::Value> {
    use tauri::Manager;
    let device = app.state::<Device>();
    device
        .0
        .as_ref()?
        .run_mobile_plugin_async(command, args)
        .await
        .ok()
}

#[cfg(target_os = "android")]
pub(crate) fn bridge() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    use tauri::Manager;
    tauri::plugin::Builder::new("device")
        .setup(|app, api| {
            let handle = api
                .register_android_plugin("com.yezi.mobile", "DeviceInfo")
                .ok();
            app.manage(Device(handle));
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn device_info(app: tauri::AppHandle) -> Option<DeviceInfo> {
    use tauri::Manager;
    let device = app.state::<Device>();
    read(
        device
            .0
            .as_ref()?
            .run_mobile_plugin_async("read", serde_json::json!({})),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preserves_os_version_and_abi_priority() {
        let response =
            serde_json::json!({"system_version":"16","abis":["arm64-v8a","armeabi-v7a"]});
        let info = read(async { serde_json::from_value(response.clone()) }).await;
        assert_eq!(serde_json::to_value(info).unwrap(), response);
    }

    #[tokio::test(start_paused = true)]
    async fn incomplete_failed_or_stalled_calls_are_unknown() {
        let invalid = serde_json::json!({"system_version":"16","abis":[]});
        assert!(read(async { serde_json::from_value(invalid) })
            .await
            .is_none());
        assert!(read(async { Err(()) }).await.is_none());
        assert!(read(std::future::pending::<Result<_, ()>>())
            .await
            .is_none());
    }
}

#[cfg(target_os = "android")]
pub(crate) async fn inspect(
    app: tauri::AppHandle,
    attempt: String,
) -> Option<yezi_core::services::ApkFacts> {
    use tauri::Manager;
    let device = app.state::<Device>();
    tokio::time::timeout(
        Duration::from_secs(60),
        device
            .0
            .as_ref()?
            .run_mobile_plugin_async("inspect", serde_json::json!({ "attemptId": attempt })),
    )
    .await
    .ok()?
    .ok()
}
