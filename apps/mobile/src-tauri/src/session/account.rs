//! Only the active core attempt supplies verification data. The WebView
//! cannot pass a URL, clipboard text or device credential to the bridge.
use super::{Platform, Reply, SessionState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{future::Future, time::Duration};
use yezi_core::services::{AccountRequest, AccountSnapshot};

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn mobile_account(
    session: SessionState<'_>,
    request: AccountRequest,
) -> Reply<AccountSnapshot> {
    let core = session.running().await?;
    let snapshot = core
        .oauth()
        .mobile_account(request)
        .await
        .map_err(|_| "account_unavailable")?;
    session.running().await?;
    Ok(snapshot)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Action {
    Copy,
    Open,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn account_action(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    action: Action,
    attempt: u64,
) -> Reply<bool> {
    let core = session.running().await?;
    #[cfg(target_os = "android")]
    let send = |command, args| crate::device::invoke(&app, command, args);
    #[cfg(not(target_os = "android"))]
    let send = |_, _| async { None };
    let done = handoff(
        session.platform(),
        action,
        || core.oauth().verification(attempt),
        send,
    )
    .await;
    session.running().await?;
    Ok(done)
}

async fn handoff<F: Future<Output = Option<Value>>>(
    platform: Platform,
    action: Action,
    current: impl Fn() -> Option<(String, String)>,
    send: impl FnOnce(&'static str, Value) -> F,
) -> bool {
    let capabilities = platform.without_installs();
    let supported = match action {
        Action::Copy => capabilities.copy_verification,
        Action::Open => capabilities.open_verification,
    };
    if !supported {
        return false;
    }
    let Some((code, url)) = current() else {
        return false;
    };
    if url != "https://github.com/login/device" {
        return false;
    }
    let (command, args) = match action {
        Action::Open => ("openVerification", json!({})),
        Action::Copy => ("copyVerification", json!({ "userCode": code })),
    };
    let Ok(Some(receipt)) = tokio::time::timeout(Duration::from_secs(3), send(command, args)).await
    else {
        return false;
    };
    receipt["done"] == true && current().is_some()
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn account_requests_accept_client_id_but_never_a_device_or_access_token() {
        let input = json!({"action":"start","generation":1,"attempt":2,"clientId":"fixture"});
        assert!(matches!(
            serde_json::from_value(input.clone()),
            Ok(AccountRequest::Start { client_id, .. }) if client_id == "fixture"
        ));
        for extra in ["client_id", "accessToken", "deviceCode", "token", "url"] {
            let mut invalid = input.clone();
            invalid[extra] = json!("fixture");
            assert!(serde_json::from_value::<AccountRequest>(invalid).is_err());
        }
        assert!(serde_json::from_value::<AccountRequest>(json!({
            "action":"poll","attempt":1,"deviceCode":"fixture"
        }))
        .is_err());
    }

    fn current() -> Option<(String, String)> {
        Some(("DEMO-CODE".into(), "https://github.com/login/device".into()))
    }

    #[tokio::test(start_paused = true)]
    async fn verification_requires_a_current_attempt_a_supported_bridge_and_an_ack() {
        let never = |_, _| async { panic!("unexpected native call") };
        for action in [Action::Open, Action::Copy] {
            assert!(!handoff(Platform::Ios, action, current, never).await);
            assert!(!handoff(Platform::Android, action, || None, never).await);
            let redirect = || {
                Some((
                    "DEMO-CODE".into(),
                    "https://github.com/login/device?x".into(),
                ))
            };
            assert!(!handoff(Platform::Android, action, redirect, never).await);
            for response in [None, Some(json!({})), Some(json!({"done":false}))] {
                assert!(
                    !handoff(Platform::Android, action, current, |_, _| async {
                        response
                    })
                    .await
                );
            }
            assert!(
                !handoff(Platform::Android, action, current, |_, _| {
                    std::future::pending()
                })
                .await
            );
            let active = Cell::new(true);
            let read = || active.get().then(current).flatten();
            let send = |command, args| {
                match action {
                    Action::Open => assert_eq!((command, args), ("openVerification", json!({}))),
                    Action::Copy => assert_eq!(
                        (command, args),
                        ("copyVerification", json!({"userCode":"DEMO-CODE"}))
                    ),
                }
                std::future::ready(Some(json!({"done":true})))
            };
            assert!(handoff(Platform::Android, action, read, send).await);
            assert!(
                !handoff(Platform::Android, action, read, |cmd, args| {
                    active.set(false);
                    send(cmd, args)
                })
                .await
            );
        }
        assert!(serde_json::from_value::<Action>(json!("browser")).is_err());
    }
}
