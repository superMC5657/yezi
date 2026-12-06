use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyTestResult {
    pub success: bool,
    pub latency_ms: u32,
    pub message: String,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn test_proxy(proxy_url: Option<String>) -> crate::AppResult<ProxyTestResult> {
    let (success, latency_ms, message, status, tested_url) =
        crate::mirror::MirrorManager::test_proxy_latency(proxy_url.as_deref()).await;
    let mut ev = crate::z_log::WideEvent::new(
        "network",
        if success {
            "proxy test ok"
        } else {
            "proxy test failed"
        },
    );
    if !tested_url.is_empty() {
        ev.field("host", crate::log_support::host_of(&tested_url));
    }
    ev.field("latency_ms", latency_ms);
    if !success {
        ev.field("reason", crate::log_support::short_reason(&message));
    }
    ev.field_opt("status", status);
    if !tested_url.is_empty() {
        ev.dev_url("url", &tested_url);
    }
    if success {
        ev.info();
    } else {
        ev.warn();
    }
    Ok(ProxyTestResult {
        success,
        latency_ms,
        message,
    })
}

#[tauri::command(rename_all = "camelCase")]
pub fn switch_mirror(state: State<'_, AppState>, mirror_id: String) -> crate::AppResult<bool> {
    // 自定义镜像准入校验前置（https 强制 + 域名校验）：拒绝理由直达前端；
    // set_active_mirror 内部再校验一次兜底其它调用方。
    crate::mirror::validate_custom_proxy(&mirror_id)?;
    let mut mirror = state.mirror.lock().map_err(|e| e.to_string())?;
    let ok = mirror.set_active_mirror(&mirror_id);
    if ok {
        let db = state.db()?;
        let _ = db.set_setting("active_mirror", &mirror_id);
    }
    Ok(ok)
}
