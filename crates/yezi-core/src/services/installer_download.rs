use crate::{AppError, AppResult, AppState};

pub use crate::installer::DownloadAssetResult;

/// 仅下载：复用安装通道（经用户配置镜像加速）+ 流式下载 + SHA-256 校验 + 进度事件，
/// 但不调用任何安装器。文件落盘至用户配置的下载目录，前端展示进度并提供“打开所在文件夹”。
pub async fn download_asset(
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
) -> AppResult<DownloadAssetResult> {
    state
        .scope(async move {
            let app_id = super::require_app_id(&app_id)?;
            // 堆上固定传输 Future，避免实例作用域、尝试编号和壳调度层反复搬移大状态。
            Box::pin(crate::installer::download::download_only(
                state.events.as_ref(),
                state,
                &app_id,
                asset_name.as_deref(),
            ))
            .await
        })
        .await
}

/// 将进度、取消与本次调用绑定；旧入口仍可不携带任务编号。
pub async fn download_asset_attempt(
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
    attempt_id: Option<u64>,
) -> AppResult<DownloadAssetResult> {
    crate::installer::with_download_attempt(attempt_id, download_asset(state, app_id, asset_name))
        .await
}

/// 协同取消指定应用的在途下载；若任务已进入安装阶段或已结束，返回 `false`。
pub fn cancel_download(state: &AppState, app_id: String) -> AppResult<bool> {
    cancel_download_attempt(state, app_id, None)
}

pub fn cancel_download_attempt(
    state: &AppState,
    app_id: String,
    attempt_id: Option<u64>,
) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    Ok(state.downloads.cancel_attempt(&app_id, attempt_id))
}

/// 在系统文件管理器中选中已下载的文件（Windows 资源管理器 /select，macOS 访达 -R，Linux 打开父目录）。
pub fn show_file_in_folder(path: &std::path::Path) -> AppResult<bool> {
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(AppError::invalid_input("文件路径为空"));
    }
    Ok(super::system::open_desktop_path(path, true)?)
}

/// 直接打开目录（若传入文件路径则打开其父目录）。
pub fn open_folder(path: &std::path::Path) -> AppResult<bool> {
    if path.as_os_str().is_empty() || path.to_string_lossy().trim().is_empty() {
        return Err(AppError::invalid_input("目录路径为空"));
    }
    Ok(super::system::open_desktop_path(path, false)?)
}

#[cfg(all(test, target_os = "linux"))]
mod lifecycle_tests {
    use crate::installer::InstallRequest;
    use crate::models::{AppDetail, DownloadState};
    use crate::runtime::{BootstrapOptions, CoreRuntime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const FIXTURE_BYTES: usize = 1024 * 1024;
    fn cached_release(id: &str, name: &str, url: &str) -> AppDetail {
        serde_json::from_value(serde_json::json!({
            "id":id, "name":"Tool", "owner":"fixture", "repo":"tool",
            "icon":"", "icon_bg":"", "description":"", "stars":0, "forks":0, "license":"",
            "latest_version":"v1", "category":"test", "category_name":"test", "is_verified":false,
            "platforms":["linux"], "changelog":"", "readme_markdown":"", "cached_at":crate::now_secs(),
            "releases":[{"name":name,"size_bytes":FIXTURE_BYTES,"os":"linux","arch":"x86_64","kind":"appimage","download_url":url,
                "sha256":"9bc1b2a288b26af7257a36277ae3816a7d4f16e89c1e7e77d0a5c48bad62b360"}]
        })).unwrap()
    }

    #[cfg(all(
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[tokio::test]
    async fn issue34_shutdown_keeps_an_accepted_managed_appimage_install_after_the_receipt_is_dropped(
    ) {
        use std::time::Duration;
        let data = tempfile::tempdir().unwrap();
        let portable = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        let id = "fixture/tool";
        let name = format!(
            "tool-linux-{}.AppImage",
            yezi_assets::TargetHost::current().arch.as_str()
        );
        let mut payload = std::fs::read("/bin/true").unwrap();
        payload[8..11].copy_from_slice(b"AI\x02");
        payload.resize(5_000_000, 0x34);
        let digest = yezi_model::sha256_digest_hex(&payload);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{name}", listener.local_addr().unwrap());
        let mut detail = cached_release(id, &name, &url);
        detail.releases[0].size_bytes = payload.len() as u64;
        detail.releases[0].sha256 = Some(digest.clone());
        let raw = yezi_assets::RawAsset::from_release_asset(&detail.releases[0]);
        detail.releases = yezi_assets::analyze_release(
            &[raw],
            &std::collections::HashMap::from([(name.clone(), digest.clone())]),
            "tool",
            yezi_assets::TargetHost::current(),
            yezi_assets::SizeGate::Strict,
        )
        .assets;
        rt.state.db().unwrap().save_app_detail(id, &detail).unwrap();

        let (headers_sent, entered) = tokio::sync::oneshot::channel();
        let (release, held) = tokio::sync::oneshot::channel();
        let server = tokio::spawn({
            let payload = payload.clone();
            async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(&payload[..20]).await.unwrap();
                headers_sent.send(()).unwrap();
                held.await.unwrap();
                socket.write_all(&payload[20..]).await.unwrap();
            }
        });
        let installer = rt.installer();
        let command = tokio::spawn({
            let dir = portable.path().display().to_string();
            async move {
                installer
                    .install_app(InstallRequest {
                        app_id: id.into(),
                        asset_name: Some(name),
                        custom_install_dir: Some(dir),
                        ..Default::default()
                    })
                    .await
            }
        });
        tokio::time::timeout(Duration::from_secs(3), entered)
            .await
            .unwrap()
            .unwrap();
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
        assert!(!rt.shutdown_within(Duration::from_millis(25)).await);
        assert!(rt.has_durable_work());
        release.send(()).unwrap();
        server.await.unwrap();
        assert!(rt.shutdown().await);
        drop(rt);

        let db = crate::db::Database::open(data.path().join("yezi.db")).unwrap();
        let installed = db.get_installed_app(id).unwrap().unwrap();
        assert_eq!(installed.asset_sha256, digest);
        assert_eq!(std::fs::read(&installed.install_path).unwrap(), payload);
        assert!(installed
            .install_path
            .starts_with(portable.path().to_str().unwrap()));
        println!("YEZI34_INSTALL lost_receipt=true shutdown_waited=true reopened_installed_bytes=5000000");
    }

    #[tokio::test]
    async fn facade_manual_archives_download_exact_bytes_without_installing() {
        let data = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        let id = "fixture/tool";
        let installer = rt.installer();
        rt.state
            .db()
            .unwrap()
            .set_setting("download_dir", downloads.path().to_str().unwrap())
            .unwrap();
        for (index, name) in [
            "tool-windows-x64.7z",
            "tool-macos-arm64.rar",
            "tool-linux-x86_64.tar.bz2",
        ]
        .into_iter()
        .enumerate()
        {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/{name}", listener.local_addr().unwrap());
            let mut detail = cached_release(id, name, &url);
            let raw = yezi_assets::RawAsset::from_release_asset(&detail.releases[0]);
            let checksums = std::collections::HashMap::from([(
                name.into(),
                detail.releases[0].sha256.clone().unwrap(),
            )]);
            let analyzed = yezi_assets::analyze_release(
                &[raw],
                &checksums,
                "tool",
                yezi_assets::TargetHost::current(),
                yezi_assets::SizeGate::Strict,
            );
            assert!(analyzed.platforms.is_empty());
            detail.releases = analyzed.assets;
            rt.state.db().unwrap().save_app_detail(id, &detail).unwrap();
            let blocked = installer
                .install_app_attempt(
                    InstallRequest {
                        app_id: id.into(),
                        asset_name: Some(name.into()),
                        ..Default::default()
                    },
                    None,
                    Some(110 + index as u64),
                )
                .await
                .unwrap_err()
                .error;
            assert!(blocked.to_string().contains("仅下载"), "{blocked:?}");
            assert_eq!(downloads.path().read_dir().unwrap().count(), index);
            let serve = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0; 2048];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                }
                assert!(request.starts_with(format!("GET /{name} HTTP/").as_bytes()));
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {FIXTURE_BYTES}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                socket.write_all(&vec![b'a'; FIXTURE_BYTES]).await.unwrap();
            });
            let result = installer
                .download_asset_attempt(id, Some(name), Some(120 + index as u64))
                .await
                .unwrap();
            serve.await.unwrap();
            let path = std::path::Path::new(&result.file_path);
            assert_eq!(
                path.file_name().unwrap().to_str().unwrap(),
                format!("fixturetool_{name}")
            );
            assert_eq!(path.parent(), Some(downloads.path()));
            assert_eq!(std::fs::read(path).unwrap(), vec![b'a'; FIXTURE_BYTES]);
            assert_eq!(
                installer.downloads_snapshot()[0].state,
                DownloadState::Verified
            );
            assert!(installer.get_installed_apps().await.unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn foreign_release_for_three_projected_hosts_downloads_only_the_named_real_archive() {
        use crate::installer::capabilities::InstallEnvironment;
        use sha2::{Digest, Sha256};
        use std::io::{Cursor, Write};
        use yezi_assets::{DetectedArch as Arch, DetectedOs as Os, TargetHost};

        // The public explicit download command intentionally has no host parameter:
        // OS/CPU only affect the preceding production capability projection.
        for (host, local, foreign, script, contents) in [
            (
                TargetHost::new(Os::Linux, Arch::X86_64),
                "linux-x64",
                (Os::Windows, Arch::Aarch64),
                "tool.cmd",
                "@echo off\r\necho fixture\r\n",
            ),
            (
                TargetHost::new(Os::Windows, Arch::Aarch64),
                "windows-arm64",
                (Os::MacOS, Arch::X86_64),
                "tool.command",
                "#!/bin/sh\nprintf 'mac fixture\\n'\n",
            ),
            (
                TargetHost::new(Os::MacOS, Arch::X86_64),
                "macos-x64",
                (Os::Linux, Arch::Aarch64),
                "tool.sh",
                "#!/bin/sh\nprintf 'linux fixture\\n'\n",
            ),
        ] {
            let (os, arch) = foreign;
            let name = format!("tool-{}-{}.zip", os.as_str(), arch.as_str());
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file(script, opts.unix_permissions(0o755))
                .unwrap();
            zip.write_all(contents.as_bytes()).unwrap();
            zip.start_file("release-notes.txt", opts).unwrap();
            zip.write_all(&vec![b'x'; FIXTURE_BYTES]).unwrap();
            let bytes = zip.finish().unwrap().into_inner();
            let sha = hex::encode(Sha256::digest(&bytes));
            let data = tempfile::tempdir().unwrap();
            let downloads = tempfile::tempdir().unwrap();
            let mut options = BootstrapOptions::new(tokio::runtime::Handle::current());
            options.data_dir = Some(data.path().into());
            options.background_tasks = false;
            options.init_logger = false;
            let rt = CoreRuntime::bootstrap(options).unwrap();
            let db_file = rusqlite::Connection::open(data.path().join("yezi.db")).unwrap();
            // Observe actual durable writes, including a transient registration later deleted.
            db_file
                .execute_batch("CREATE TABLE observed_download_side_effects(name TEXT NOT NULL);")
                .unwrap();
            for table in [
                "installed_apps",
                "installation_instances",
                "installer_evidence",
                "lifecycle_operations",
                "installation_revisions",
                "uninstall_history",
                "desktop_shortcuts",
            ] {
                for action in ["INSERT", "UPDATE", "DELETE"] {
                    db_file
                        .execute_batch(&format!(
                            "CREATE TRIGGER watch_{table}_{action} AFTER {action} ON {table}
                         BEGIN INSERT INTO observed_download_side_effects VALUES ('{table}'); END;"
                        ))
                        .unwrap();
                }
            }
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let id = "fixture/tool";
            let url = format!("http://{}/{name}", listener.local_addr().unwrap());
            let mut detail = cached_release(id, &name, &url);
            let selected = &mut detail.releases[0];
            selected.os = os.as_str().into();
            selected.arch = arch.as_str().into();
            selected.kind = yezi_model::AssetKind::PortableZip.as_str().into();
            selected.sha256 = Some(sha.clone());
            selected.size_bytes = bytes.len() as u64;
            let mut compatible = selected.clone();
            compatible.name = format!("tool-{local}.zip");
            compatible.os = host.os.as_str().into();
            compatible.arch = host.arch.as_str().into();
            compatible.download_url =
                format!("http://{}/not-selected.zip", listener.local_addr().unwrap());
            detail.releases.insert(0, compatible);
            InstallEnvironment::default().project(&mut detail, host);
            assert!(detail.releases[0].actions.unwrap().install.can_attempt());
            let foreign_actions = detail.releases[1].actions.unwrap();
            assert!(
                foreign_actions.download.can_attempt() && !foreign_actions.install.can_attempt()
            );
            {
                let db = rt.state.db().unwrap();
                db.set_setting("download_dir", downloads.path().to_str().unwrap())
                    .unwrap();
                db.save_app_detail(id, &detail).unwrap();
            }
            let send = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let size = socket.read(&mut buf).await.unwrap();
                assert!(buf[..size].starts_with(format!("GET /{name} HTTP/").as_bytes()));
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(&bytes).await.unwrap();
            };
            let installer = rt.installer();
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
                tokio::join!(
                    installer.download_asset_attempt(id, Some(&name), Some(310)),
                    send
                )
            })
            .await
            .expect("both the facade and the single exact GET must finish");
            let result = result.unwrap();
            assert!(result.verified);
            assert_eq!(result.sha256, sha);
            assert_eq!(result.file_name, format!("fixturetool_{name}"));
            assert_eq!(result.dir, downloads.path());
            assert_eq!(result.file_path, downloads.path().join(&result.file_name));
            assert_eq!(std::fs::read(&result.file_path).unwrap(), bytes);
            assert_eq!(std::fs::read_dir(downloads.path()).unwrap().count(), 1);
            let writes: u32 = db_file
                .query_row(
                    "SELECT count(*) FROM observed_download_side_effects",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                writes, 0,
                "unexpected installation, ownership or shortcut write for {local}"
            );
            assert!(installer.get_installed_apps().await.unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn facade_manual_archive_cache_withdrawal_and_unsigned_transport() {
        let data = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        let installer = rt.installer();
        let id = "fixture/tool";
        let name = "tool-macos-arm64.rar";
        rt.state
            .db()
            .unwrap()
            .set_setting("download_dir", downloads.path().to_str().unwrap())
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{name}", listener.local_addr().unwrap());
        let mut detail = cached_release(id, name, &url);
        let asset = &mut detail.releases[0];
        asset.kind = "other".into();
        asset.arch = "aarch64".into();
        asset.os = "macos".into();
        let expected = asset.sha256.take();
        rt.state.db().unwrap().save_app_detail(id, &detail).unwrap();

        // End-of-stream framing is a real response without Content-Length.
        let serve = |status: &'static str, body: Vec<u8>| {
            let listener = &listener;
            async move {
                let (mut conn, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let n = conn.read(&mut buf).await.unwrap();
                assert!(buf[..n].starts_with(format!("GET /{name} ").as_bytes()));
                conn.write_all(
                    format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n").as_bytes(),
                )
                .await
                .unwrap();
                conn.write_all(&body).await.unwrap();
            }
        };
        let fetch = |attempt| installer.download_asset_attempt(id, Some(name), Some(attempt));
        let (first, ()) = tokio::join!(fetch(40), serve("200 OK", vec![b'a'; FIXTURE_BYTES]));
        let first = first.unwrap();
        assert!(!first.verified);
        assert_eq!(
            installer.downloads_snapshot()[0].state,
            DownloadState::CompletedUnverified
        );
        let path = first.file_path;
        detail.releases[0].sha256 = expected;
        rt.state.db().unwrap().save_app_detail(id, &detail).unwrap();
        // No HTTP server accepts during the cache hit.
        let hit = tokio::time::timeout(std::time::Duration::from_secs(5), fetch(41))
            .await
            .unwrap()
            .unwrap();
        assert!(hit.verified);
        assert_eq!(hit.file_path, path);

        // An invalid cache must not be returned as success, even if the release
        // no longer serves the asset. Restore only after validating fresh bytes.
        std::fs::write(&path, b"stale local bytes").unwrap();
        let (withdrawn, ()) = tokio::join!(fetch(42), serve("404 Not Found", Vec::new()));
        assert!(withdrawn.is_err());
        assert_eq!(
            installer.downloads_snapshot()[0].state,
            DownloadState::Error
        );
        let (wrong, ()) = tokio::join!(fetch(43), serve("200 OK", vec![b'x'; FIXTURE_BYTES]));
        assert!(matches!(wrong, Err(crate::AppError::IntegrityMismatch(_))));
        assert_eq!(
            installer.downloads_snapshot()[0].state,
            DownloadState::Tampered
        );
        let (retry, ()) = tokio::join!(fetch(44), serve("200 OK", vec![b'a'; FIXTURE_BYTES]));
        let retry = retry.unwrap();
        assert!(retry.verified);
        assert_eq!(retry.file_path, path);
        assert_eq!(std::fs::read(&path).unwrap(), vec![b'a'; FIXTURE_BYTES]);
        assert_eq!(downloads.path().read_dir().unwrap().count(), 1);
        assert!(installer.get_installed_apps().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn facade_mismatch_is_a_final_receipt_and_no_installer_is_called() {
        let data = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let mut options = BootstrapOptions::new(tokio::runtime::Handle::current());
        options.data_dir = Some(data.path().into());
        options.background_tasks = false;
        options.init_logger = false;
        let rt = CoreRuntime::bootstrap(options).unwrap();
        let id = "fixture/tool";
        let name = "tool-x86_64.AppImage";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        let serve = tokio::spawn(async move {
            for byte in *b"bba" {
                let content = vec![byte; FIXTURE_BYTES];
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut request = [0; 2048];
                assert!(sock.read(&mut request).await.unwrap() > 0);
                sock.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        content.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
                sock.write_all(&content).await.unwrap();
            }
        });
        let detail = cached_release(id, name, &url);
        rt.state.db().unwrap().save_app_detail(id, &detail).unwrap();
        rt.state
            .db()
            .unwrap()
            .set_setting("download_dir", downloads.path().to_str().unwrap())
            .unwrap();
        let installer = rt.installer();
        for (attempt, install) in [(21, false), (22, true)] {
            let error = if install {
                installer
                    .install_app_attempt(
                        InstallRequest {
                            app_id: id.into(),
                            asset_name: Some(name.into()),
                            ..Default::default()
                        },
                        None,
                        Some(attempt),
                    )
                    .await
                    .unwrap_err()
                    .error
            } else {
                installer
                    .download_asset_attempt(id, Some(name), Some(attempt))
                    .await
                    .unwrap_err()
            };
            assert!(
                matches!(error, crate::AppError::IntegrityMismatch(_)),
                "{error:?}"
            );
            let snapshot = installer.downloads_snapshot();
            assert_eq!(snapshot[0].state, DownloadState::Tampered);
            assert_eq!(snapshot[0].attempt_id, Some(attempt));
            assert!(!installer
                .cancel_download_attempt(id, Some(attempt))
                .unwrap());
            assert!(installer.get_installed_apps().await.unwrap().is_empty());
            assert_eq!(downloads.path().read_dir().unwrap().count(), 0);
        }
        let result = installer
            .download_asset_attempt(id, Some(name), Some(23))
            .await
            .unwrap();
        assert!(result.verified);
        assert_eq!(
            std::fs::read(result.file_path).unwrap(),
            vec![b'a'; FIXTURE_BYTES]
        );
        assert_eq!(
            installer.downloads_snapshot()[0].state,
            DownloadState::Verified
        );
        serve.await.unwrap();
    }
    #[tokio::test]
    async fn facade_reports_cancel_or_idle_timeout_while_headers_are_pending() {
        let data = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        let installer = rt.installer();
        let id = "fixture/tool";
        let name = "tool-x86_64.AppImage";
        rt.state
            .db()
            .unwrap()
            .set_setting("download_dir", downloads.path().to_str().unwrap())
            .unwrap();
        for (attempt, install, cancel) in [
            (31, false, true),
            (32, true, true),
            (33, false, false),
            (34, true, false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/waiting", listener.local_addr().unwrap());
            rt.state
                .db()
                .unwrap()
                .save_app_detail(id, &cached_release(id, name, &url))
                .unwrap();
            let command = async {
                if install {
                    installer
                        .install_app_attempt(
                            InstallRequest {
                                app_id: id.into(),
                                asset_name: Some(name.into()),
                                ..Default::default()
                            },
                            None,
                            Some(attempt),
                        )
                        .await
                        .unwrap_err()
                        .error
                } else {
                    installer
                        .download_asset_attempt(id, Some(name), Some(attempt))
                        .await
                        .unwrap_err()
                }
            };
            let blocked = async {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                assert!(sock.read(&mut buf).await.unwrap() > 0);
                if cancel {
                    assert!(installer
                        .cancel_download_attempt(id, Some(attempt))
                        .unwrap());
                } else {
                    // Advance the runtime clock only after the server has read
                    // the real GET; keep the socket open throughout the stall.
                    tokio::time::pause();
                    tokio::time::advance(std::time::Duration::from_secs(
                        yezi_net::config::get_project_config()
                            .network
                            .chunk_timeout_seconds
                            + 1,
                    ))
                    .await;
                    tokio::time::resume();
                }
                while sock.read(&mut buf).await.unwrap_or(0) > 0 {}
            };
            let (error, ()) = tokio::time::timeout(std::time::Duration::from_secs(120), async {
                tokio::join!(command, blocked)
            })
            .await
            .unwrap();
            if cancel {
                assert_eq!(
                    crate::services::cancellation_stage(&error),
                    Some(crate::services::CancellationStage::Download)
                );
                assert_eq!(
                    installer.downloads_snapshot()[0].state,
                    DownloadState::Cancelled
                );
            } else {
                assert!(error.to_string().contains("响应头超时"), "{error}");
                assert_eq!(
                    installer.downloads_snapshot()[0].state,
                    DownloadState::Error
                );
            }
            assert!(!installer
                .cancel_download_attempt(id, Some(attempt))
                .unwrap());
            assert!(installer.get_installed_apps().await.unwrap().is_empty());
            assert_eq!(downloads.path().read_dir().unwrap().count(), 0);
            if attempt == 34 {
                // Retry through the same facade, cached release and socket address. Only
                // the server's behaviour changes; the old attempt must remain retired.
                let retry = installer.download_asset_attempt(id, Some(name), Some(35));
                let respond = async {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut request = [0; 2048];
                    assert!(sock.read(&mut request).await.unwrap() > 0);
                    assert!(request.starts_with(b"GET /waiting "));
                    sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {FIXTURE_BYTES}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                    sock.write_all(&vec![b'a'; FIXTURE_BYTES]).await.unwrap();
                };
                let (result, ()) =
                    tokio::time::timeout(std::time::Duration::from_secs(30), async {
                        tokio::join!(retry, respond)
                    })
                    .await
                    .unwrap();
                let result = result.unwrap();
                assert!(result.verified);
                assert_eq!(
                    std::fs::read(result.file_path).unwrap(),
                    vec![b'a'; FIXTURE_BYTES]
                );
                let snapshot = installer.downloads_snapshot();
                assert_eq!(snapshot[0].state, DownloadState::Verified);
                assert_eq!(snapshot[0].attempt_id, Some(35));
                assert!(!snapshot[0]
                    .message
                    .as_deref()
                    .unwrap_or_default()
                    .contains("超时"));
                assert!(!installer.cancel_download_attempt(id, Some(34)).unwrap());
                assert!(installer.get_installed_apps().await.unwrap().is_empty());
            }
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn split_download_binds_displayed_release_and_asset_before_any_transfer() {
    use crate::{
        installer::download,
        models::ReleaseTarget,
        test_support::{serve, Reply},
    };
    let data = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let state = crate::AppState::test_with_dir(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
        data.path().into(),
    );
    let id = "yetone/cumora";
    let mut item = crate::services::tests::sample_item(id);
    item.release_repo = Some("yetone/cumora-releases".into());
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    state
        .db()
        .unwrap()
        .set_setting("download_dir", output.path().to_str().unwrap())
        .unwrap();
    let bytes = vec![b'x'; 5_000_000];
    let sha = crate::sha256_digest_hex(&bytes);
    let asset = serve(move |_| Reply::ok(bytes.clone())).await;
    let name = "Cumora-Setup-0.21.1.exe";
    let url = format!("{}/{name}", asset.base);
    let release = serde_json::json!({"node_id":"R1","tag_name":"v0.21.1","assets":[{"id":9,"name":name,"browser_download_url":url,"size":5_000_000,"digest":format!("sha256:{sha}")}]});
    let server = serve(move |req| {
        if req.starts_with("GET /repos/yetone/cumora-releases/releases/latest ") {
            Reply::ok(release.to_string())
        } else if req.starts_with("GET /repos/yetone/cumora ") {
            Reply::ok(r#"{"private":false}"#)
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    let mut expected = ReleaseTarget {
        repo: "yetone/cumora-releases".into(),
        id: "R1".into(),
        tag: "v0.21.1".into(),
        assets: None,
    };
    let run = async |target: ReleaseTarget| {
        crate::FIXTURE_RELEASE_API
            .scope(server.base.clone(), async {
                download::download_bound(
                    state.events.as_ref(),
                    &state,
                    id,
                    Some(name),
                    Some(&target),
                )
                .await
            })
            .await
    };
    let mut replaced = expected.clone();
    replaced.assets = Some([(name.into(), "old".into())].into());
    for wrong in [
        replaced,
        ReleaseTarget {
            id: "R0".into(),
            ..expected.clone()
        },
        ReleaseTarget {
            repo: id.into(),
            ..expected.clone()
        },
        ReleaseTarget {
            tag: "v0.20".into(),
            ..expected.clone()
        },
    ] {
        let error = run(wrong).await.unwrap_err();
        assert!(error.to_string().contains("重新确认"), "{error}");
    }
    assert_eq!(asset.hits(), 0);
    let detail = state
        .db()
        .unwrap()
        .get_app_detail(id, None)
        .unwrap()
        .unwrap();
    let token = download::source_token(&expected.tag, &detail.releases[0]).unwrap();
    expected.assets = Some([(name.into(), token)].into());
    let receipt = run(expected).await.unwrap();
    assert!(receipt.verified);
    assert_eq!(receipt.sha256, sha);
    assert!(receipt.file_name.starts_with("yetonecumora_"));
    assert_eq!(asset.hits(), 1);
}
