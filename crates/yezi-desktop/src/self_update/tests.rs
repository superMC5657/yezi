use super::install::{
    install_linux_appimage_to, install_macos_bundle_into, resolve_macos_app_bundle_from_exe,
    resolve_relaunch_command, stage_linux_deb_to, swap_macos_bundle_with, windows_installer_args,
};
use super::*;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use yezi_net::config::{get_project_config, AppConfig};
use yezi_net::test_support::{dead_addr, serve, Reply};

fn generate_test_keypair_and_sign(payload: &[u8], file_label: &str) -> (String, String) {
    let kp = minisign::KeyPair::generate_unencrypted_keypair().expect("generate test keypair");
    let pk_box = kp.pk.to_box().expect("pubkey box").into_string();
    let pk_b64 = BASE64_STANDARD.encode(pk_box.as_bytes());
    let sig_b64 = sign_with_keypair(&kp, payload, file_label);
    (pk_b64, sig_b64)
}

fn sign_with_keypair(kp: &minisign::KeyPair, payload: &[u8], file_label: &str) -> String {
    let trusted = format!("timestamp:1796525615\tfile:{file_label}");
    let sig_box = minisign::sign(
        Some(&kp.pk),
        &kp.sk,
        std::io::Cursor::new(payload),
        Some(&trusted),
        Some("untrusted comment: test minisign key"),
    )
    .expect("sign payload");
    let sig_text = sig_box.into_string();
    BASE64_STANDARD.encode(sig_text.as_bytes())
}

fn manifest_json(version: &str, url: &str, signature: &str, keys: &[&str]) -> String {
    let mut platforms = serde_json::Map::new();
    for key in keys {
        platforms.insert(
            (*key).to_string(),
            serde_json::json!({
                "url": url,
                "signature": signature,
                "name": "YeZi-test-pkg.bin"
            }),
        );
    }
    serde_json::json!({
        "version": version,
        "notes": "Test release notes",
        "pub_date": "2026-12-06T00:00:00Z",
        "platforms": platforms
    })
    .to_string()
}

#[tokio::test]
async fn endpoint_fallback_recovers_when_primary_fails_and_errors_when_all_fail() {
    let failing = serve(|_| Reply::status("503 Service Unavailable").body("down")).await;
    let body = manifest_json(
        "v99.0.0",
        "https://example.invalid/YeZi_99.0.0.exe",
        "c2ln",
        &["windows-x86_64"],
    );
    let healthy = serve(move |_| Reply::ok(body.clone())).await;

    let endpoints = vec![
        format!("http://{}/latest-cn.json", dead_addr()),
        format!("{}/latest-cn.json", failing.base),
        format!("{}/latest.json", healthy.base),
    ];

    let found = check_for_update_with(&endpoints, "0.2.4", TargetPlatform::WindowsX8664)
        .await
        .expect("fallback endpoint should succeed")
        .expect("v99.0.0 > 0.2.4 should produce PendingClientUpdate");

    assert_eq!(found.version, "99.0.0");
    assert_eq!(found.current_version, "0.2.4");
    assert_eq!(found.platform_key, "windows-x86_64");
    assert_eq!(found.endpoint_used, format!("{}/latest.json", healthy.base));
    assert_eq!(failing.hits(), 1);
    assert_eq!(healthy.hits(), 1);

    let all_bad = vec![
        format!("http://{}/a.json", dead_addr()),
        format!("{}/b.json", failing.base),
    ];
    let err = check_for_update_with(&all_bad, "0.2.4", TargetPlatform::WindowsX8664)
        .await
        .expect_err("all failing endpoints should return Err");
    assert!(matches!(err, SelfUpdateError::ManifestFetch(_)));
}

#[tokio::test]
async fn version_comparison_respects_v_prefix_and_ignores_same_or_older() {
    for remote in ["0.2.4", "v0.2.4", "V0.2.3", "0.2.4-preview.1"] {
        let json = manifest_json(
            remote,
            "https://example.invalid/a.exe",
            "c2ln",
            &["windows-x86_64"],
        );
        let srv = serve(move |_| Reply::ok(json.clone())).await;
        let res = check_for_update_with(
            &[format!("{}/latest.json", srv.base)],
            "0.2.4",
            TargetPlatform::WindowsX8664,
        )
        .await
        .expect("check should succeed");
        assert!(
            res.is_none(),
            "remote={remote} should not trigger update over 0.2.4"
        );
    }

    for (remote, normalized) in [("v0.2.5", "0.2.5"), ("0.3.0", "0.3.0"), ("V1.0.0", "1.0.0")] {
        let json = manifest_json(
            remote,
            "https://example.invalid/a.exe",
            "c2ln",
            &["windows-x86_64"],
        );
        let srv = serve(move |_| Reply::ok(json.clone())).await;
        let res = check_for_update_with(
            &[format!("{}/latest.json", srv.base)],
            "0.2.4",
            TargetPlatform::WindowsX8664,
        )
        .await
        .expect("check should succeed")
        .expect("newer version should return update");
        assert_eq!(res.version, normalized);
    }
}

#[test]
fn platform_key_mapping_covers_windows_macos_linux_appimage_and_deb() {
    let win = TargetPlatform::from_os_arch("windows", "x86_64", false).unwrap();
    assert_eq!(win.manifest_keys(), &["windows-x86_64"]);

    let mac_arm = TargetPlatform::from_os_arch("macos", "aarch64", false).unwrap();
    assert_eq!(mac_arm.manifest_keys(), &["darwin-aarch64"]);

    let mac_x64 = TargetPlatform::from_os_arch("macos", "x86_64", false).unwrap();
    assert_eq!(mac_x64.manifest_keys(), &["darwin-x86_64"]);

    let linux_appimage = TargetPlatform::from_os_arch("linux", "x86_64", true).unwrap();
    assert_eq!(
        linux_appimage.manifest_keys(),
        &["linux-x86_64-appimage", "linux-x86_64"]
    );

    let linux_deb = TargetPlatform::from_os_arch("linux", "x86_64", false).unwrap();
    assert_eq!(linux_deb.manifest_keys(), &["linux-x86_64-deb"]);

    assert!(matches!(
        TargetPlatform::from_os_arch("freebsd", "x86_64", false),
        Err(SelfUpdateError::UnsupportedPlatform(_))
    ));

    // AppImage 优先 linux-x86_64-appimage，不存在时回退 linux-x86_64。
    let mut platforms = HashMap::new();
    platforms.insert(
        "linux-x86_64".to_string(),
        PlatformAsset {
            url: "https://example.invalid/YeZi.AppImage".to_string(),
            signature: "c2ln".to_string(),
            name: None,
            size: None,
            sha256: None,
        },
    );
    let manifest = UpdateManifest {
        version: "0.2.5".to_string(),
        notes: None,
        pub_date: None,
        platforms,
    };
    let (selected_key, _) = select_platform_asset(&manifest, linux_appimage).unwrap();
    assert_eq!(selected_key, "linux-x86_64");
}

#[test]
fn channel_selects_preview_vs_stable_endpoints() {
    let cfg = get_project_config();
    assert!(cfg.app.is_stable(), "统一基线默认通道应为 stable");
    let active = endpoints_for_active_channel();
    assert_eq!(active, cfg.updater.endpoints_stable);
    assert!(active[0].ends_with("/latest-cn.json"));
    assert!(active[1].ends_with("/latest.json"));

    let preview_app = AppConfig {
        identifier: "com.yezi.app".to_string(),
        channel: yezi_model::ReleaseChannel::Preview,
    };
    let preview_endpoints = cfg.updater.endpoints_for_channel(&preview_app);
    assert_eq!(preview_endpoints, cfg.updater.endpoints_preview.as_slice());
    assert!(preview_endpoints[0].ends_with("/latest-preview-cn.json"));
    assert!(preview_endpoints[1].ends_with("/latest-preview.json"));

    assert_eq!(
        endpoints_for_channel(yezi_model::ReleaseChannel::Preview),
        cfg.updater.endpoints_preview
    );
    assert_eq!(
        endpoints_for_channel(yezi_model::ReleaseChannel::Stable),
        cfg.updater.endpoints_stable
    );
}

#[tokio::test]
async fn download_and_verify_streams_progress_and_succeeds_with_valid_minisign() {
    let payload: Vec<u8> = (0..(96 * 1024)).map(|i| (i % 251) as u8).collect();
    let (pubkey_b64, sig_b64) = generate_test_keypair_and_sign(&payload, "YeZi_0.2.5.exe");

    let payload_for_srv = payload.clone();
    let srv = serve(move |_| Reply::ok(payload_for_srv.clone())).await;

    let manifest_body = manifest_json(
        "0.2.5",
        &format!("{}/YeZi_0.2.5.exe", srv.base),
        &sig_b64,
        &["windows-x86_64"],
    );
    let manifest_srv = serve(move |_| Reply::ok(manifest_body.clone())).await;

    let update = check_for_update_with(
        &[format!("{}/latest.json", manifest_srv.base)],
        "0.2.4",
        TargetPlatform::WindowsX8664,
    )
    .await
    .unwrap()
    .unwrap();

    let tmp_dir = tempfile::tempdir().unwrap();
    let progress_events = Arc::new(Mutex::new(Vec::<ClientUpdateProgress>::new()));
    let progress_ref = progress_events.clone();

    let verified_path =
        download_and_verify_with_pubkey(&update, tmp_dir.path(), &pubkey_b64, None, move |p| {
            progress_ref.lock().unwrap().push(p);
        })
        .await
        .expect("valid signature should download and verify");

    assert!(verified_path.starts_with(self_update_cache_dir(tmp_dir.path())));
    assert!(verified_path.is_file());
    assert_eq!(std::fs::read(&verified_path).unwrap(), payload);

    let events = progress_events.lock().unwrap();
    assert!(!events.is_empty());
    assert_eq!(events.first().unwrap().downloaded, 0);
    assert_eq!(events.last().unwrap().downloaded, payload.len() as u64);
    assert_eq!(events.last().unwrap().total, Some(payload.len() as u64));
    for pair in events.windows(2) {
        assert!(pair[1].downloaded >= pair[0].downloaded);
    }

    // 缓存目录中仅保留转正后的最终文件，无任何 `.tmp` 残留。
    let entries: Vec<_> = std::fs::read_dir(self_update_cache_dir(tmp_dir.path()))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(entries.len(), 1);
}

#[tokio::test]
async fn download_and_verify_blocks_tampered_payload_and_wrong_key_with_zero_temp_leftovers() {
    let original_payload = b"yezi-valid-installer-binary-payload-v0.2.5".to_vec();
    let (pubkey_a, sig_a) = generate_test_keypair_and_sign(&original_payload, "YeZi_0.2.5.exe");

    // 1. 篡改 1 字节。
    let mut tampered_payload = original_payload.clone();
    tampered_payload[10] ^= 0x01;
    let tampered_srv = serve(move |_| Reply::ok(tampered_payload.clone())).await;

    let update_tampered = PendingClientUpdate {
        version: "0.2.5".to_string(),
        current_version: "0.2.4".to_string(),
        notes: String::new(),
        pub_date: None,
        url: format!("{}/YeZi_0.2.5.exe", tampered_srv.base),
        signature: sig_a.clone(),
        platform_key: "windows-x86_64".to_string(),
        endpoint_used: String::new(),
        asset_name: Some("YeZi_0.2.5.exe".to_string()),
        size: None,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let err =
        download_and_verify_with_pubkey(&update_tampered, tmp_dir.path(), &pubkey_a, None, |_| {})
            .await
            .expect_err("tampered payload must fail verification");
    assert!(matches!(err, SelfUpdateError::SignatureInvalid(_)));
    assert_eq!(
        std::fs::read_dir(self_update_cache_dir(tmp_dir.path()))
            .unwrap()
            .count(),
        0,
        "temp directory must have zero leftovers after tampered payload"
    );

    // 2. 未篡改载荷但使用错误密钥签发（KeyPair B 签名 vs KeyPair A 公钥）。
    let (_pubkey_b, sig_b) = generate_test_keypair_and_sign(&original_payload, "YeZi_0.2.5.exe");
    let clean_srv = serve(move |_| Reply::ok(original_payload.clone())).await;
    let update_wrong_key = PendingClientUpdate {
        url: format!("{}/YeZi_0.2.5.exe", clean_srv.base),
        signature: sig_b,
        ..update_tampered
    };

    let err =
        download_and_verify_with_pubkey(&update_wrong_key, tmp_dir.path(), &pubkey_a, None, |_| {})
            .await
            .expect_err("wrong signing key must fail verification");
    assert!(matches!(err, SelfUpdateError::SignatureInvalid(_)));
    assert_eq!(
        std::fs::read_dir(self_update_cache_dir(tmp_dir.path()))
            .unwrap()
            .count(),
        0,
        "temp directory must have zero leftovers after wrong-key rejection"
    );
}

#[tokio::test]
async fn download_and_verify_supports_cancellation_without_leftover_files() {
    let payload = vec![b'Y'; 4096];
    let (pubkey_b64, sig_b64) = generate_test_keypair_and_sign(&payload, "YeZi_0.2.5.exe");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&payload[..512]).await;
            let _ = sock.flush().await;
            let _ = hold_rx.await;
        }
    });

    let update = PendingClientUpdate {
        version: "0.2.5".to_string(),
        current_version: "0.2.4".to_string(),
        notes: String::new(),
        pub_date: None,
        url: format!("http://{addr}/YeZi_0.2.5.exe"),
        signature: sig_b64,
        platform_key: "windows-x86_64".to_string(),
        endpoint_used: String::new(),
        asset_name: Some("YeZi_0.2.5.exe".to_string()),
        size: None,
    };

    let tmp_dir = tempfile::tempdir().unwrap();
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);

    let res = download_and_verify_with_pubkey(
        &update,
        tmp_dir.path(),
        &pubkey_b64,
        Some(cancel_rx),
        move |p| {
            if p.downloaded > 0 {
                let _ = cancel_tx.send(true);
            }
        },
    )
    .await;
    let _ = hold_tx.send(());

    assert!(matches!(res, Err(SelfUpdateError::Cancelled)));
    assert_eq!(
        std::fs::read_dir(self_update_cache_dir(tmp_dir.path()))
            .unwrap()
            .count(),
        0,
        "cancelled download must delete temp file"
    );
}

#[test]
fn baseline_v0_2_4_manifest_and_sig_fixture_are_compatible() {
    let manifest_json = include_str!("fixtures/latest-v0.2.4.json");
    let exe_sig_fixture = include_str!("fixtures/YeZi_0.2.4_x64-setup.exe.sig").trim();

    let manifest: UpdateManifest =
        serde_json::from_str(manifest_json).expect("v0.2.4 latest.json fixture must parse");
    assert_eq!(
        parse_semver(&manifest.version).unwrap().to_string(),
        "0.2.4"
    );

    for key in [
        "windows-x86_64",
        "linux-x86_64-deb",
        "linux-x86_64-appimage",
        "linux-x86_64",
        "darwin-aarch64",
        "darwin-x86_64",
    ] {
        let asset = manifest
            .platforms
            .get(key)
            .unwrap_or_else(|| panic!("missing platform {key} in v0.2.4 fixture"));
        decode_signature(&asset.signature)
            .unwrap_or_else(|e| panic!("failed to decode signature for {key}: {e}"));
    }

    assert_eq!(
        manifest.platforms["windows-x86_64"].signature.trim(),
        exe_sig_fixture
    );

    let baseline_pubkey = &get_project_config().updater.pubkey;
    decode_public_key(baseline_pubkey).expect("baseline pubkey in config/yezi.toml must decode");

    // 对真实 .sig 传入占位字节，应命中 InvalidSignature（而非 UnexpectedKeyId 或解码错误），
    // 证明基线公钥的 Key ID 与 Tauri 签名格式完全兼容。
    let err = verify_bytes(b"placeholder-bytes", baseline_pubkey, exe_sig_fixture)
        .expect_err("placeholder bytes must not verify against real installer signature");
    let msg = err.to_string();
    assert!(
        matches!(err, SelfUpdateError::SignatureInvalid(_))
            && msg.contains("signature verification failed"),
        "expected SignatureInvalid(signature verification failed) with matching key ID, got: {msg}"
    );
}

fn build_test_macos_app_tar_gz(archive_path: &Path, binary_contents: &[u8]) {
    let file = std::fs::File::create(archive_path).unwrap();
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut builder = tar::Builder::new(gz);

    let mut plist_hdr = tar::Header::new_gnu();
    let plist_data =
        b"<plist><dict><key>CFBundleExecutable</key><string>yezi</string></dict></plist>";
    plist_hdr.set_size(plist_data.len() as u64);
    plist_hdr.set_mode(0o644);
    plist_hdr.set_cksum();
    builder
        .append_data(
            &mut plist_hdr,
            "YeZi.app/Contents/Info.plist",
            &plist_data[..],
        )
        .unwrap();

    let mut bin_hdr = tar::Header::new_gnu();
    bin_hdr.set_size(binary_contents.len() as u64);
    bin_hdr.set_mode(0o755);
    bin_hdr.set_cksum();
    builder
        .append_data(
            &mut bin_hdr,
            "YeZi.app/Contents/MacOS/yezi",
            binary_contents,
        )
        .unwrap();

    let gz = builder.into_inner().unwrap();
    gz.finish().unwrap();
}

#[test]
fn macos_bundle_extract_swap_and_rollback_preserve_existing_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let apps_dir = dir.path().join("Applications");
    let target_app = apps_dir.join("YeZi.app");
    let old_bin = target_app.join("Contents/MacOS/yezi");
    std::fs::create_dir_all(old_bin.parent().unwrap()).unwrap();
    std::fs::write(&old_bin, b"old-v1-binary").unwrap();

    assert_eq!(
        resolve_macos_app_bundle_from_exe(&old_bin).unwrap(),
        target_app
    );

    let archive = dir.path().join("YeZi_aarch64.app.tar.gz");
    build_test_macos_app_tar_gz(&archive, b"new-v2-binary");

    let outcome = install_macos_bundle_into(&archive, &target_app).unwrap();
    assert_eq!(outcome, InstallOutcome::ReadyToRestart);
    assert_eq!(std::fs::read(&old_bin).unwrap(), b"new-v2-binary");
    // 同卷目录下仅保留 YeZi.app，无 staging/bak 残留。
    assert_eq!(std::fs::read_dir(&apps_dir).unwrap().count(), 1);

    // 模拟第二步原子切入失败 -> 必须回滚旧版本并保留原有二进制内容。
    let staged_v3 = dir.path().join("staged_v3").join("YeZi.app");
    let staged_v3_bin = staged_v3.join("Contents/MacOS/yezi");
    std::fs::create_dir_all(staged_v3_bin.parent().unwrap()).unwrap();
    std::fs::write(&staged_v3_bin, b"broken-v3-binary").unwrap();

    let mut call_idx = 0usize;
    let err = swap_macos_bundle_with(&staged_v3, &target_app, |from, to| {
        call_idx += 1;
        if call_idx == 2 {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated swap failure",
            ))
        } else {
            std::fs::rename(from, to)
        }
    })
    .expect_err("second rename failure must abort and roll back");

    assert!(err.to_string().contains("已回滚旧版本"));
    assert_eq!(std::fs::read(&old_bin).unwrap(), b"new-v2-binary");
}

#[test]
fn linux_appimage_atomic_replace_and_deb_manual_handoff_and_windows_args_and_relaunch() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Linux AppImage 同文件系统原子替换 + 清理临时文件。
    let appimage_target = dir.path().join("YeZi.AppImage");
    std::fs::write(&appimage_target, b"old-appimage").unwrap();
    let downloaded_appimage = dir.path().join("cache").join("YeZi_0.2.5_amd64.AppImage");
    std::fs::create_dir_all(downloaded_appimage.parent().unwrap()).unwrap();
    std::fs::write(&downloaded_appimage, b"new-appimage-v0.2.5").unwrap();

    let outcome = install_linux_appimage_to(&downloaded_appimage, &appimage_target).unwrap();
    assert_eq!(outcome, InstallOutcome::ReadyToRestart);
    assert_eq!(
        std::fs::read(&appimage_target).unwrap(),
        b"new-appimage-v0.2.5"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&appimage_target)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }

    // 2. Linux .deb 落盘至下载目录并返回 ManualInstallRequired(path)。
    let downloaded_deb = dir.path().join("cache").join("YeZi_0.2.5_amd64.deb");
    std::fs::write(&downloaded_deb, b"deb-bytes").unwrap();
    let downloads_dir = dir.path().join("Downloads");
    let deb_outcome = stage_linux_deb_to(&downloaded_deb, &downloads_dir).unwrap();
    let expected_deb = downloads_dir.join("YeZi_0.2.5_amd64.deb");
    assert_eq!(
        deb_outcome,
        InstallOutcome::ManualInstallRequired(expected_deb.clone())
    );
    assert_eq!(std::fs::read(&expected_deb).unwrap(), b"deb-bytes");

    // 3. Both real NSIS templates consume the exact handoff arguments.
    let args = windows_installer_args();
    assert_eq!(args, ["/P", "/UPDATE", "/R"]);
    for template in [
        include_str!("../../../../packaging/windows/installer.nsi"),
        include_str!("../../../../apps/tauri/src-tauri/nsis/installer.nsi"),
    ] {
        for arg in &args {
            assert!(
                template.contains(&format!(r#""{arg}""#)),
                "missing NSIS argument {arg}"
            );
        }
    }

    // 4. 三平台重启命令解析。
    let (mac_prog, mac_args) = resolve_relaunch_command(
        Path::new("/Applications/YeZi.app/Contents/MacOS/yezi"),
        None,
        "macos",
    );
    assert_eq!(mac_prog, Path::new("open"));
    assert_eq!(mac_args, vec!["-n", "/Applications/YeZi.app"]);

    let (linux_prog, linux_args) = resolve_relaunch_command(
        Path::new("/tmp/.mount_YeZi/usr/bin/yezi"),
        Some(std::ffi::OsStr::new("/home/u/YeZi.AppImage")),
        "linux",
    );
    assert_eq!(linux_prog, Path::new("/home/u/YeZi.AppImage"));
    assert!(linux_args.is_empty());

    let (win_prog, win_args) = resolve_relaunch_command(
        Path::new("C:\\Users\\u\\AppData\\Local\\Programs\\YeZi\\yezi.exe"),
        None,
        "windows",
    );
    assert_eq!(
        win_prog,
        Path::new("C:\\Users\\u\\AppData\\Local\\Programs\\YeZi\\yezi.exe")
    );
    assert!(win_args.is_empty());
}

#[test]
fn verify_bytes_accepts_real_minisign_signature_in_tauri_base64_envelope() {
    // 与 Tauri updater 同格式：公钥与 `.sig` 均为 minisign 文本整体 base64 编码。
    let payload = b"YeZi real installer payload for positive signature regression";
    let (pk_b64, sig_b64) = generate_test_keypair_and_sign(payload, "YeZi_9.9.9_x64-setup.exe");
    verify_bytes(payload, &pk_b64, &sig_b64).expect("valid signature must verify Ok(())");

    let mut tampered = payload.to_vec();
    tampered[0] ^= 0xff;
    assert!(matches!(
        verify_bytes(&tampered, &pk_b64, &sig_b64),
        Err(SelfUpdateError::SignatureInvalid(_))
    ));
}

#[tokio::test]
async fn endpoint_missing_target_platform_falls_back_to_next_endpoint() {
    let mac_only = manifest_json(
        "v99.0.0",
        "https://example.invalid/YeZi.app.tar.gz",
        "c2ln",
        &["darwin-aarch64"],
    );
    let no_platform = serve(move |_| Reply::ok(mac_only.clone())).await;
    let full = manifest_json(
        "v99.0.0",
        "https://example.invalid/YeZi_99.0.0.exe",
        "c2ln",
        &["windows-x86_64"],
    );
    let healthy = serve(move |_| Reply::ok(full.clone())).await;

    let endpoints = vec![
        format!("{}/latest.json", no_platform.base),
        format!("{}/latest.json", healthy.base),
    ];
    let found = check_for_update_with(&endpoints, "0.2.4", TargetPlatform::WindowsX8664)
        .await
        .expect("UnsupportedPlatform on first endpoint must not abort fallback")
        .expect("second endpoint provides windows asset");
    assert_eq!(found.endpoint_used, format!("{}/latest.json", healthy.base));
    assert_eq!(no_platform.hits(), 1);

    let only_bad = vec![format!("{}/latest.json", no_platform.base)];
    let err = check_for_update_with(&only_bad, "0.2.4", TargetPlatform::WindowsX8664)
        .await
        .expect_err("no endpoint provides target platform");
    assert!(matches!(err, SelfUpdateError::UnsupportedPlatform(_)));
}

#[test]
fn self_update_download_bypasses_proxy_only_for_mirror_host() {
    let mirror_host = yezi_net::proxy::default_mirror_host();
    let mirrored =
        format!("https://{mirror_host}/https://github.com/o/r/releases/download/v1/a.exe");
    assert_eq!(
        super::verify::self_update_bypass_hosts(&mirrored),
        vec![mirror_host]
    );
    assert!(super::verify::self_update_bypass_hosts(
        "https://github.com/o/r/releases/download/v1/a.exe"
    )
    .is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_restart_launcher_runs_only_a_temporary_inert_fixture_and_reports_spawn_failure() {
    let work = tempfile::tempdir().unwrap();
    let marker = work.path().join("relaunched");
    let args = [
        "-c".into(),
        "printf '%s' restarted > \"$1\"".into(),
        "fixture".into(),
        marker.display().to_string(),
    ];
    let mut child = super::install::spawn_relaunch_command(Path::new("/bin/sh"), &args).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "restarted");
    assert!(matches!(
        super::install::spawn_relaunch_command(&work.path().join("missing"), &[]),
        Err(SelfUpdateError::Install(_))
    ));
}

#[tokio::test]
async fn legacy_stable_fixture_has_the_exact_release_routes_used_by_the_core_candidate() {
    let fixture = include_str!("fixtures/latest-v0.2.4.json");
    let server = serve(move |_| Reply::ok(fixture)).await;
    for target in [
        TargetPlatform::WindowsX8664,
        TargetPlatform::DarwinAarch64,
        TargetPlatform::DarwinX8664,
        TargetPlatform::LinuxX8664AppImage,
        TargetPlatform::LinuxX8664Deb,
    ] {
        let offer = manifest::check_release_update(
            std::slice::from_ref(&server.base),
            "0.2.3",
            target,
            Some(yezi_model::ReleaseChannel::Stable),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(offer.version, "0.2.4");
        assert_eq!(offer.platform_key, target.primary_key());
    }
}
