use super::*;
use crate::runtime::{BootstrapOptions, CoreRuntime};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(target_os = "linux")]
use yezi_net::test_support::{serve, Reply};

fn runtime(channel: crate::ReleaseChannel) -> (tempfile::TempDir, Arc<CoreRuntime>) {
    let dir = tempfile::tempdir().unwrap();
    let mut options =
        BootstrapOptions::new(tokio::runtime::Handle::current()).with_channel(channel);
    options.data_dir = Some(dir.path().join("data"));
    options.background_tasks = false;
    options.register_protocol = false;
    options.init_logger = false;
    let core = CoreRuntime::bootstrap(options).unwrap();
    (dir, core)
}

#[tokio::test]
async fn restart_requires_a_completed_offer_and_remains_retryable_after_a_launch_error() {
    let (_, core) = runtime(crate::ReleaseChannel::Preview);
    let updater = core.client_update();
    assert!(updater.request_restart_on_exit().is_err());
    assert!(updater
        .restart_with(false, || panic!("idle should not restart"))
        .await
        .is_err());
    updater.tasks.lock().stage = Stage::Ready("99.0.0".into());
    updater.request_restart_on_exit().unwrap();
    assert!(updater
        .restart_with(false, || panic!("before exit must not restart"))
        .await
        .is_err());
    let marker_dir = tempfile::tempdir().unwrap();
    let marker = marker_dir.path().join("after-failure");
    assert!(updater
        .restart_with(true, || {
            Err(SelfUpdateError::Install("fixture launch error".into()))
        })
        .await
        .is_err());
    assert!(
        matches!(updater.check_with(async { panic!("ready must not check the network") }).await.unwrap(),
        ClientUpdateCheck::Ready { version } if version == "99.0.0")
    );
    let mark = marker.clone();
    updater
        .restart_with(false, move || {
            std::fs::write(mark, "relaunch accepted")?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        "relaunch accepted"
    );
    assert!(matches!(&updater.tasks.lock().stage, Stage::Idle));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn signed_deb_network_error_cancel_wrong_key_and_retry_use_same_offer_without_installing() {
    assert!(
        std::env::var_os("APPIMAGE").is_none(),
        "This fixture tests the manual deb branch only; run without APPIMAGE"
    );
    const PAYLOAD: &[u8] = include_bytes!("fixtures/offline.deb");
    const SIG: &str = include_str!("fixtures/offline.deb.sig");
    const KEY: &str = include_str!("fixtures/offline.pub.b64");
    let (dir, core) = runtime(crate::ReleaseChannel::Stable);
    let downloads = dir.path().join("downloaded packages");
    core.settings()
        .save_setting("download_dir", downloads.to_str().unwrap())
        .unwrap();
    let updater = core.client_update();
    let (_preview_dir, preview) = runtime(crate::ReleaseChannel::Preview);
    let preview = preview.client_update();

    let uses = Arc::new(AtomicUsize::new(0));
    let uses_copy = Arc::clone(&uses);
    let server = serve(move |_| {
        if uses_copy.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::status("503 Service Unavailable")
        } else {
            Reply::ok(PAYLOAD)
        }
    })
    .await;
    let update = PendingClientUpdate {
        version: "99.0.0".into(),
        current_version: "0.3.0".into(),
        notes: "Inert signed test fixture".into(),
        pub_date: None,
        url: format!("{}/YeZiFixture.deb", server.base),
        signature: SIG.trim().into(),
        platform_key: "linux-x86_64-deb".into(),
        endpoint_used: format!("{}/latest.json", server.base),
        asset_name: Some("YeZiFixture.deb".into()),
        size: Some(PAYLOAD.len() as u64),
    };
    let ClientUpdateCheck::Available(offer) = updater
        .check_with(async { Ok(Some(update)) })
        .await
        .unwrap()
    else {
        panic!("expected update");
    };
    let offer_id = offer.id;
    assert!(updater.releases_url().ends_with("/releases/latest"));
    assert!(preview.releases_url().ends_with("/releases"));
    assert!(!preview.cancel(offer_id));
    assert!(preview
        .download_and_install_with(offer_id, |_| {}, Some(KEY))
        .await
        .is_err());
    assert!(updater
        .download_and_install_with(offer_id + 1, |_| {}, Some(KEY))
        .await
        .is_err());
    assert_eq!(server.hits(), 0);

    let attempt = updater
        .download_and_install_with(offer_id, |_| {}, Some(KEY))
        .await;
    assert!(matches!(attempt, Err(SelfUpdateError::Download(_))));
    assert!(!downloads.exists());

    let cancellation = updater.clone();
    let attempt = updater
        .download_and_install_with(
            offer_id,
            move |_| {
                assert!(!cancellation.cancel(offer_id + 1));
                assert!(cancellation.cancel(offer_id));
            },
            Some(KEY),
        )
        .await;
    assert!(matches!(attempt, Err(SelfUpdateError::Cancelled)));
    assert!(!downloads.exists());

    let wrong_key = crate::config::get_project_config().updater.pubkey.as_str();
    let attempt = updater
        .download_and_install_with(offer_id, |_| {}, Some(wrong_key))
        .await;
    assert!(matches!(attempt, Err(SelfUpdateError::SignatureInvalid(_))));
    assert!(!downloads.exists());
    assert_eq!(
        std::fs::read_dir(self_update::self_update_cache_dir(&updater.data_dir))
            .unwrap()
            .count(),
        0
    );

    let mut progress = Vec::new();
    let result = updater
        .download_and_install_with(offer_id, |event| progress.push(event), Some(KEY))
        .await
        .unwrap();
    let destination = downloads.join("YeZiFixture.deb");
    assert_eq!(
        result,
        InstallOutcome::ManualInstallRequired(destination.clone())
    );
    assert_eq!(std::fs::read(destination).unwrap(), PAYLOAD);
    assert_eq!(server.hits(), 4);
    assert_eq!(progress.first().unwrap().downloaded, 0);
    assert_eq!(progress.last().unwrap().downloaded, PAYLOAD.len() as u64);
    assert!(
        updater.request_restart_on_exit().is_err(),
        "a manually staged deb is not an installed update"
    );
    assert!(!updater.cancel(offer_id));
}
