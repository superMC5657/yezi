pub use crate::proxy::{AndroidNetwork, AndroidProxyStatus};
use crate::AppState;
use serde::{Deserialize, Serialize};

/// Same admission policy for custom mirror edits and tests. A blank value
/// returns to the upstream download route without changing the OS proxy.
pub fn prepare_mirror_input(input: &str) -> Result<String, String> {
    let value = crate::mirror::mirror_setting(input);
    crate::mirror::validate_custom_proxy(&value)?;
    Ok(value)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyTestResult {
    pub success: bool,
    pub latency_ms: u32,
    pub message: String,
}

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
        ev.field(
            "reason",
            if tested_url.is_empty() {
                "invalid"
            } else {
                "unreachable"
            },
        );
    }
    ev.field_opt("status", status);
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

pub fn switch_mirror(state: &AppState, mirror_id: String) -> crate::AppResult<bool> {
    super::settings::save_setting_inner(state, "active_mirror", &mirror_id)
}
