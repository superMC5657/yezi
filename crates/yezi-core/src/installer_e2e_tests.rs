#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "installer_e2e_windows_handoff.rs"]
mod windows_handoff;

use crate::github::CatalogService;
use crate::installer::download::select_download_asset;
use crate::installer::engine::{EngineEnv, InstallEngine, InstallRequest};
use crate::installer::inplace;
use crate::installer::plan::{
    build_install_plan, inspect_existing_layout, InstallStrategy, InstalledLayout,
    LayoutProbeContext, PlanInput,
};
use crate::installer::{AssetKind, InstallMode, InstallPlacement, InstallScope, InstallerHost};
use crate::repositories::DetailSources;
use crate::{AppResult, AppState};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use yezi_assets::vocab::{DetectedArch, DetectedOs};
use yezi_assets::TargetHost;
use yezi_db::Database;
use yezi_model::models::{DownloadState, InstalledApp, ReleaseAsset, VersionSource};
use yezi_net::events::EventHub;
use yezi_net::test_support::{serve, Reply, TestServer};

#[cfg(target_os = "linux")]
tokio::task_local! {pub(crate) static DEB_API: String;}

tokio::task_local! { pub(crate) static CHECKSUM_HOST_FIXTURE: TargetHost; }

tokio::task_local! { static PRIVATE_RPM_TRANSACTIONS: bool; }
tokio::task_local! { static FIXTURE_APPX_DEPLOYMENT: bool; }

/// The durable worker changes task ownership, not the authority of a test
/// fixture. In particular a synthetic GitHub base must never fall back to
/// public networking just because its caller's receipt is dropped.
pub(crate) fn retain_installer_fixture_scope<F: std::future::Future>(
    work: F,
) -> impl std::future::Future<Output = F::Output> {
    let work = Box::pin(work);
    let host = CHECKSUM_HOST_FIXTURE.try_with(|value| *value).ok();
    let rpm = PRIVATE_RPM_TRANSACTIONS.try_with(|value| *value).ok();
    let appx = FIXTURE_APPX_DEPLOYMENT.try_with(|value| *value).ok();
    let work = Box::pin(async move {
        match host {
            Some(host) => CHECKSUM_HOST_FIXTURE.scope(host, work).await,
            None => work.await,
        }
    });
    let work = Box::pin(async move {
        match rpm {
            Some(rpm) => PRIVATE_RPM_TRANSACTIONS.scope(rpm, work).await,
            None => work.await,
        }
    });
    let work = Box::pin(async move {
        match appx {
            Some(appx) => FIXTURE_APPX_DEPLOYMENT.scope(appx, work).await,
            None => work.await,
        }
    });
    #[cfg(target_os = "linux")]
    let work = {
        let api = DEB_API.try_with(Clone::clone).ok();
        let sandbox = crate::installer::DebSandbox::current();
        let work = Box::pin(async move {
            match api {
                Some(api) => DEB_API.scope(api, work).await,
                None => work.await,
            }
        });
        Box::pin(async move {
            match sandbox {
                Some(sandbox) => sandbox.scope(work).await,
                None => work.await,
            }
        })
    };
    work
}

struct SourcesHost<'a> {
    state: &'a AppState,
    sources: DetailSources<'a>,
    system_tools: bool,
}

impl InstallerHost for SourcesHost<'_> {
    fn install_environment_probe(&self) -> crate::installer::capabilities::EnvironmentProbe {
        let fixture = crate::installer::capabilities::InstallEnvironment {
            windows_app_deployment: FIXTURE_APPX_DEPLOYMENT
                .try_with(|allowed| *allowed)
                .unwrap_or(false),
            deb_tools: self.system_tools,
            rpm_tool: self.system_tools,
            private_rpm_transactions: PRIVATE_RPM_TRANSACTIONS.try_with(|b| *b).unwrap_or(false),
            pkexec: self.system_tools,
            ..Default::default()
        };
        Box::new(move || fixture)
    }
    fn uninstaller_source(&self) -> crate::installer::UninstallerSource {
        // This simulated installation reports its own uninstaller. Never scan
        // the machine or fall back to an unrelated product.
        |_, id, _, command| {
            if id == "e2eowner/e2eexttool" {
                command.map(str::to_owned)
            } else {
                None
            }
        }
    }
    fn history_db(&self) -> Option<Arc<std::sync::Mutex<Database>>> {
        self.state.history_db()
    }
    fn installer_data_dir(&self) -> Option<PathBuf> {
        self.state.installer_data_dir()
    }

    fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        self.state.db()
    }

    fn mirror(&self) -> &std::sync::Mutex<yezi_net::mirror::MirrorManager> {
        &self.state.mirror
    }

    fn downloads(&self) -> &crate::installer::DownloadRegistry {
        &self.state.downloads
    }

    fn install_locks(&self) -> &crate::installer::InstallLockRegistry {
        &self.state.install_locks
    }

    fn get_catalog_item(&self, app_id: &str) -> Option<yezi_model::CatalogItem> {
        self.state.catalog.get_catalog_item(app_id)
    }

    fn resolve_detail<'a>(
        &'a self,
        app_id: &'a str,
        revalidate: bool,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = crate::AppResult<yezi_model::models::AppDetail>>
                + Send
                + 'a,
        >,
    > {
        let sources = self.sources;
        Box::pin(async move {
            if revalidate {
                crate::repositories::detail_service::resolve_app_detail_revalidated(
                    self.state, sources, app_id,
                )
                .await
            } else {
                crate::repositories::detail_service::resolve_app_detail(
                    self.state, sources, app_id, false,
                )
                .await
            }
        })
    }
}

async fn install_or_update_with_sources(
    hub: Option<&EventHub>,
    state: &AppState,
    sources: DetailSources<'_>,
    req: InstallRequest,
    env: impl Into<EngineEnv>,
) -> AppResult<InstalledApp> {
    let host = SourcesHost {
        state,
        sources,
        system_tools: true,
    };
    InstallEngine::install_or_update_with_env(hub, &host, req, env).await
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn synthetic_pe(subsystem: u16, extra: &[u8]) -> Vec<u8> {
    let e_lfanew = 0x80usize;
    let opt_offset = e_lfanew + 24;
    let header_end = 0x200usize;
    let raw_size = extra.len().max(1).next_multiple_of(0x200);
    let mut buf = vec![0u8; header_end + raw_size];
    buf[0..2].copy_from_slice(b"MZ");
    buf[0x3c..0x40].copy_from_slice(&(e_lfanew as u32).to_le_bytes());
    buf[e_lfanew..e_lfanew + 4].copy_from_slice(b"PE\0\0");
    buf[e_lfanew + 4..e_lfanew + 6].copy_from_slice(&0x8664u16.to_le_bytes());
    buf[e_lfanew + 6..e_lfanew + 8].copy_from_slice(&1u16.to_le_bytes());
    buf[e_lfanew + 20..e_lfanew + 22].copy_from_slice(&240u16.to_le_bytes());
    buf[e_lfanew + 22..e_lfanew + 24].copy_from_slice(&0x22u16.to_le_bytes());
    buf[opt_offset + 16..opt_offset + 20].copy_from_slice(&0x1000u32.to_le_bytes());
    buf[opt_offset + 24..opt_offset + 32].copy_from_slice(&0x140000000u64.to_le_bytes());
    for (offset, value) in [(32, 0x1000u32), (36, 0x200), (56, 0x2000), (60, 0x200)] {
        buf[opt_offset + offset..opt_offset + offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let section = opt_offset + 240;
    buf[section..section + 5].copy_from_slice(b".text");
    for (offset, value) in [
        (8, extra.len() as u32),
        (12, 0x1000),
        (16, raw_size as u32),
        (20, header_end as u32),
        (36, 0x60000020),
    ] {
        buf[section + offset..section + offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    buf[opt_offset..opt_offset + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
    buf[opt_offset + 68..opt_offset + 70].copy_from_slice(&subsystem.to_le_bytes());
    if !extra.is_empty() {
        let start = header_end;
        buf[start..start + extra.len()].copy_from_slice(extra);
    }
    buf
}

// PE32+ import directory with one DLL descriptor and a null terminator in .text.
fn synthetic_cli_with_import(dll: &str) -> Vec<u8> {
    let mut image = synthetic_pe(3, &[0; 0x200]);
    let optional = 0x80 + 24;
    for (offset, value) in [
        (optional + 108, 16u32),
        (optional + 120, 0x1080),
        (optional + 124, 40),
        (0x280, 0x10d0),
        (0x28c, 0x10b0),
        (0x290, 0x10d0),
    ] {
        image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    assert!(dll.len() < 0x20);
    image[0x2b0..0x2b0 + dll.len()].copy_from_slice(dll.as_bytes());
    image
}

fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cursor);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    cursor.into_inner()
}

struct MockReleaseSpec<'a> {
    tag_name: &'a str,
    /// `(asset_name, declared_json_size, raw_bytes, include_in_checksums)`
    assets: Vec<(&'a str, u64, Vec<u8>, bool)>,
}

async fn start_mock_github(spec: MockReleaseSpec<'_>) -> TestServer {
    start_mock_github_logged(spec, Default::default(), false).await
}

type RequestLog = Arc<std::sync::Mutex<Vec<String>>>;
async fn start_mock_github_logged(
    spec: MockReleaseSpec<'_>,
    log: Option<RequestLog>,
    damaged_payload: bool,
) -> TestServer {
    start_mock_github_retirable(spec, log, damaged_payload, None).await
}

async fn start_mock_github_retirable(
    spec: MockReleaseSpec<'_>,
    log: Option<RequestLog>,
    damaged_payload: bool,
    retired: Option<Arc<std::sync::atomic::AtomicBool>>,
) -> TestServer {
    start_mock_github_asset_identity(spec, log, damaged_payload, retired, None).await
}

async fn start_mock_github_asset_identity(
    spec: MockReleaseSpec<'_>,
    log: Option<RequestLog>,
    damaged_payload: bool,
    retired: Option<Arc<std::sync::atomic::AtomicBool>>,
    asset_delta: Option<Arc<std::sync::atomic::AtomicU64>>,
) -> TestServer {
    let tag = spec.tag_name.to_string();
    let mut checksums = String::new();
    let mut payloads: HashMap<String, Vec<u8>> = HashMap::new();
    let mut meta: Vec<(String, u64)> = Vec::new();

    for (name, size, bytes, verify) in spec.assets {
        if verify {
            let sum = sha256_hex(&bytes);
            checksums.push_str(&format!("{sum}  {name}\n"));
        }
        meta.push((name.to_string(), size));
        payloads.insert(name.to_string(), bytes);
    }

    let has_checksums = !checksums.is_empty();
    let checksum_bytes = checksums.into_bytes();
    let revision_header = format!("\"{}-{}\"", tag, sha256_hex(&checksum_bytes));
    let payloads = Arc::new(payloads);

    serve(move |req| {
        if let Some(log) = &log {
            log.lock().unwrap().push(req.to_string());
        }
        if retired.as_ref().is_some_and(|r| r.load(std::sync::atomic::Ordering::SeqCst)) {
            return Reply::status("410 Gone");
        }
        let first_line = req.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("");
        let base_host = req
            .lines()
            .find_map(|l| {
                let lower = l.to_ascii_lowercase();
                lower
                    .strip_prefix("host:")
                    .map(|_| l[5..].trim().to_string())
            })
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let origin = format!("http://{base_host}");

        if let Some(asset_name) = path.strip_prefix("/dl/") {
            if asset_name == "SHA256SUMS" && has_checksums {
                return Reply::ok(checksum_bytes.clone());
            }
            if let Some(bytes) = payloads.get(asset_name) {
                return Reply::ok(if damaged_payload {
                    b"corrupt download".to_vec()
                } else {
                    bytes.clone()
                });
            }
            return Reply::status("404 Not Found");
        }

        if path.contains("/releases") {
            let asset_delta = asset_delta.as_ref().map_or(0, |n| n.load(std::sync::atomic::Ordering::SeqCst));
            let tag_header = if asset_delta == 0 { revision_header.clone() } else {
                format!("\"asset-change-{asset_delta}-{}\"", revision_header.trim_matches('"'))
            };
            if log.is_some()
                && req.lines().any(|s| {
                    s.split_once(':').is_some_and(|(key, value)| {
                        key.eq_ignore_ascii_case("if-none-match") && value.trim() == tag_header
                    })
                })
            {
                if let Some(log) = &log {
                    log.lock().unwrap().push("→304".into());
                }
                return Reply::status("304 Not Modified").header("ETag", tag_header);
            }
            let mut json_assets: Vec<serde_json::Value> = meta
                .iter().enumerate()
                .map(|(index,(name, size))| {
                    serde_json::json!({
                        "id":9_007_199_254_740_993u64 + index as u64 + asset_delta,
                        "name": name,
                        "size": size,
                        "digest": payloads.get(name).map(|data|format!("sha256:{}",sha256_hex(data))),
                        "browser_download_url": format!("{origin}/dl/{name}")
                    })
                })
                .collect();
            if has_checksums {
                json_assets.push(serde_json::json!({
                    "name": "SHA256SUMS",
                    "size": checksum_bytes.len() as u64,
                    "browser_download_url": format!("{origin}/dl/SHA256SUMS")
                }));
            }
            let release = serde_json::json!({
                "tag_name": tag,
                "body": format!("Release {tag}"),
                "assets": json_assets
            });
            if path.ends_with("/releases/latest") {
                let reply = Reply::ok(release.to_string());
                return if log.is_some() {
                    reply.header("ETag", tag_header)
                } else {
                    reply
                };
            }
            return Reply::ok(serde_json::json!([release]).to_string());
        }

        if path.contains("/readme") {
            return Reply::ok("# Mock App");
        }

        Reply::ok(
            serde_json::json!({
                "name": "mock",
                "stargazers_count": 42,
                "forks_count": 5,
                "default_branch": "main"
            })
            .to_string(),
        )
    })
    .await
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn same_default_asset_survives_304_cache_healing_and_refresh_before_download() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/selection_entry_release.json"
    ))
    .unwrap();
    let app_id = fixture["app_id"].as_str().unwrap();
    let primary = fixture["primary"].as_str().unwrap();
    for reversed in [false, true] {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(tmp.path());
        let expected_bytes = fixture["payload"].as_str().unwrap().as_bytes();
        let expected_hash = fixture["sha256"].as_str().unwrap();
        let mut assets = vec![
            (primary, 8_000_000, expected_bytes.to_vec(), true),
            (
                "studio-2.0-linux-x64-cli.AppImage",
                8_000_000,
                b"other role".to_vec(),
                true,
            ),
            (
                "studio-canary-2.0-linux-x64.AppImage",
                8_000_000,
                b"other channel".to_vec(),
                true,
            ),
            (
                "viewer-2.0-linux-x64.AppImage",
                8_000_000,
                b"other product".to_vec(),
                true,
            ),
        ];
        if reversed {
            assets.reverse();
        }
        let log = RequestLog::default();
        let server = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: fixture["tag"].as_str().unwrap(),
                assets,
            },
            Some(log.clone()),
            false,
        )
        .await;
        let sources = DetailSources {
            github_api_base: Some(&server.base),
            forge: None,
        };
        let host = SourcesHost {
            state: &state,
            sources,
            system_tools: true,
        };
        let assert_default = |detail: &crate::models::AppDetail| {
            let defaults: Vec<_> = detail.releases.iter().filter(|a| a.recommended).collect();
            assert_eq!(defaults.len(), 1, "{:?}", detail.releases);
            assert_eq!(defaults[0].name, primary);
            assert_eq!(defaults[0].sha256.as_deref(), Some(expected_hash));
        };
        let mut fresh = host.resolve_detail(app_id, false).await.unwrap();
        assert_default(&fresh);
        let source_id = |detail: &crate::models::AppDetail| {
            let mut asset = detail
                .releases
                .iter()
                .find(|a| a.name == primary)
                .unwrap()
                .clone();
            assert!(asset.upstream_id.is_some());
            // The unverified case must not use a SHA or a cache timestamp as a surrogate app_id.
            asset.sha256 = None;
            crate::installer::download::source_token(&detail.core.latest_version, &asset).unwrap()
        };
        let origin = source_id(&fresh);
        // Old cache projection: the filename, URL and digest are release facts;
        // recommendation, type and platform reconstructed on this host are not.
        for a in &mut fresh.releases {
            a.recommended = a.name.starts_with("viewer");
            a.kind = "other".into();
            a.os = "windows".into();
        }
        fresh.releases.reverse();
        state.db().unwrap().save_app_detail(app_id, &fresh).unwrap();
        let before = server.hits();
        assert_default(&host.resolve_detail(app_id, false).await.unwrap());
        assert_eq!(server.hits(), before);
        let refreshed = host.resolve_detail(app_id, true).await.unwrap();
        assert_default(&refreshed);
        assert!(log.lock().unwrap().iter().any(|r| r == "→304"));
        assert_eq!(source_id(&refreshed), origin);
        let mut changed = refreshed.clone();
        changed.cached_at = Some(2); // cache age is not a release identifier
        assert_eq!(source_id(&changed), origin);
        changed
            .releases
            .iter_mut()
            .find(|a| a.name == primary)
            .unwrap()
            .upstream_id = Some("123".into());
        assert_ne!(source_id(&changed), origin);
        let forced =
            crate::repositories::detail_service::resolve_app_detail(&state, sources, app_id, true)
                .await
                .unwrap();
        assert_default(&forced);
        let old_path = tmp.path().join("studio");
        let layout = InstalledLayout::YeziPortableDir {
            app_dir: tmp.path().into(),
            entry_path: old_path.clone(),
            kind_hint: Some(AssetKind::PortableZip),
        };
        let old = InstalledApp {
            app_id: app_id.into(),
            app_name: "Studio".into(),
            version: "1.0".into(),
            installed_at: 1,
            version_source: crate::models::VersionSource::Auto,
            install_method: "portable_zip".into(),
            install_scope: Some(crate::models::InstallScope::YeziPortable),
            install_path: old_path.to_string_lossy().into(),
            asset_name: "studio-1.0-linux-x64.zip".into(),
            asset_sha256: "original".into(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };
        for entry in ["home", "list", "batch"] {
            // Each user entry represents a fresh download. Keep its on-disk cache
            // separate while preserving the same release and installed identity.
            let destination = tmp.path().join("downloads").join(entry);
            std::fs::create_dir_all(&destination).unwrap();
            state
                .db()
                .unwrap()
                .set_setting("download_dir", &destination.to_string_lossy())
                .unwrap();
            let intent = &fixture["intents"][entry];
            let mode = match intent["mode"].as_str().unwrap() {
                "install" => InstallMode::Install,
                "update" => InstallMode::Update,
                _ => unreachable!(),
            };
            if mode == InstallMode::Update {
                state.db().unwrap().save_installed_app(&old).unwrap();
            }
            let target_layout = if mode == InstallMode::Update {
                &layout
            } else {
                &InstalledLayout::None
            };
            let (_, planned) = crate::installer::download::select_download_asset_with_plan(
                &host,
                app_id,
                mode,
                target_layout,
                intent["asset"].as_str(),
                TargetHost::current(),
            )
            .await
            .unwrap_or_else(|e| panic!("{entry}: {e}"));
            assert_eq!(planned.name, primary, "{entry}");
            assert_eq!(planned.sha256.as_deref(), Some(expected_hash), "{entry}");
            let hub = EventHub::new(16);
            log.lock().unwrap().clear();
            let got =
                crate::installer::download::download_only(&hub, &host, app_id, Some(&planned.name))
                    .await
                    .unwrap();
            assert!(got.verified);
            assert_eq!(got.sha256, expected_hash);
            assert_eq!(std::fs::read(got.file_path).unwrap(), expected_bytes);
            let calls = log.lock().unwrap();
            let gets = calls
                .iter()
                .filter_map(|s| s.lines().next()?.split_whitespace().nth(1))
                .filter(|path| path.starts_with("/dl/") && *path != "/dl/SHA256SUMS")
                .collect::<Vec<_>>();
            assert_eq!(gets, [format!("/dl/{primary}")], "{entry}");
        }
    }
}

#[tokio::test]
async fn download_only_verifies_the_exact_sidecar_after_same_release_guest_enablement() {
    let app = "acme/studio";
    let x86 = "studio-win-x86.msi";
    let sidecar = "studio-win-x86.msi.sha256";
    let bytes = b"isolated publisher installer receipt";
    let digest = sha256_hex(bytes);
    let log = RequestLog::default();
    let requests = log.clone();
    let manifest = digest.clone();
    // No release-level digest and no SHA256SUMS: exactly one publisher sidecar.
    let server=serve(move |req| {
        requests.lock().unwrap().push(req.to_owned());
        let path=req.lines().next().and_then(|r|r.split_ascii_whitespace().nth(1)).unwrap();
        if path.ends_with("/releases/latest") {
            if req.to_ascii_lowercase().contains("if-none-match: \"original\"") {
                requests.lock().unwrap().push("→304".into());
                return Reply::status("304 Not Modified");
            }
            let host=req.lines().find_map(|h|{let (k,v)=h.split_once(':')?;k.eq_ignore_ascii_case("host").then(||v.trim())}).unwrap();
            return Reply::ok(serde_json::json!({"tag_name":"1.0","body":"fixture","assets":[
                {"name":x86,"id":31,"size":2_000_000,"browser_download_url":format!("http://{host}/dl/{x86}")},
                {"name":sidecar,"id":32,"size":65,"browser_download_url":format!("http://{host}/dl/{sidecar}")}
            ]}).to_string()).header("etag","\"original\"");
        }
        match path.strip_prefix("/dl/") {
            Some(name) if name==x86=>Reply::ok(bytes.to_vec()),
            Some(name) if name==sidecar=>Reply::ok(format!("{manifest}\n")),
            Some(_)=>Reply::status("404 Not Found"),
            _ if path.ends_with("/readme")=>Reply::ok("# Studio"),
            _=>Reply::ok(r#"{"name":"studio","default_branch":"main"}"#),
        }
    }).await;
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let host = SourcesHost {
        state: &state,
        sources: DetailSources {
            github_api_base: Some(&server.base),
            forge: None,
        },
        system_tools: false,
    };
    let native = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let before = CHECKSUM_HOST_FIXTURE
        .scope(native, host.resolve_detail(app, false))
        .await
        .unwrap();
    assert_eq!(
        before
            .releases
            .iter()
            .find(|a| a.name == x86)
            .unwrap()
            .sha256,
        None
    );
    let count = |asset: &str| {
        log.lock()
            .unwrap()
            .iter()
            .filter(|r| {
                r.lines().next().is_some_and(|r| {
                    r.split_ascii_whitespace()
                        .nth(1)
                        .and_then(|p| p.strip_prefix("/dl/"))
                        == Some(asset)
                })
            })
            .count()
    };
    assert_eq!(count(sidecar), 0);
    let guest = native.with_confirmed_guest(DetectedArch::X86);
    let events = EventHub::new(16);
    let verified = CHECKSUM_HOST_FIXTURE
        .scope(
            guest,
            crate::installer::download::download_only(&events, &host, app, Some(x86)),
        )
        .await
        .unwrap();
    // The public receipt uses the on-disk, repository-prefixed name.
    assert_eq!(verified.file_name, format!("acmestudio_{x86}"));
    assert!(verified.verified);
    assert_eq!(verified.sha256, digest);
    assert_eq!(std::fs::read(&verified.file_path).unwrap(), bytes);
    assert!(log.lock().unwrap().iter().any(|r| r == "→304"));
    let _ = CHECKSUM_HOST_FIXTURE
        .scope(guest, host.resolve_detail(app, true))
        .await
        .unwrap();
    assert_eq!(count(sidecar), 1);
    assert_eq!(count(x86), 1);
}

// Hold a real Release response open before any asset URL can be selected.
#[tokio::test]
async fn cancelling_real_release_request_releases_both_command_paths() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for install in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let (state, downloads, _) = setup_state(directory.path());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let release_seen = Arc::new(tokio::sync::Notify::new());
        let observed = Arc::clone(&release_seen);
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let observed = Arc::clone(&observed);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut chunk = [0u8; 512];
                    while head.len() < 8192 && !head.windows(4).any(|c| c == b"\r\n\r\n") {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        head.extend_from_slice(&chunk[..n]);
                    }
                    let req = String::from_utf8_lossy(&head);
                    if req.lines().next().unwrap_or("").contains("/releases") {
                        observed.notify_one();
                        // Do not send headers. Closing the client on cancel releases this reader.
                        let _ = socket.read(&mut chunk).await;
                    } else {
                        let body = r#"{"name":"tool","default_branch":"main","stargazers_count":0,"forks_count":0}"#;
                        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                        let _ = socket.write_all(reply.as_bytes()).await;
                    }
                });
            }
        });
        let id = "acme/tool";
        let host = SourcesHost {
            state: &state,
            system_tools: true,
            sources: DetailSources {
                github_api_base: Some(&base),
                forge: None,
            },
        };
        let events = EventHub::new(16);
        let work = crate::installer::with_download_attempt(Some(44), async {
            if install {
                InstallEngine::install_or_update_with_env(
                    Some(&events),
                    &host,
                    InstallRequest {
                        app_id: id.into(),
                        ..Default::default()
                    },
                    win_host(),
                )
                .await
                .map(|_| ())
            } else {
                crate::installer::download::download_only(&events, &host, id, None)
                    .await
                    .map(|_| ())
            }
        });
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(work, async {
                release_seen.notified().await;
                assert!(state.downloads.cancel_attempt(id, Some(44)));
            })
        })
        .await
        .expect("local Release barrier");
        server.abort();
        assert!(result.unwrap_err().is_cancelled());
        assert_eq!(
            state.downloads.snapshot().first().unwrap().state,
            DownloadState::Cancelled
        );
        assert!(state.install_locks.try_acquire(id).is_ok());
        assert!(!state.downloads.cancel_attempt(id, Some(44)));
        assert_eq!(downloads.read_dir().unwrap().count(), 0);
    }
}

fn setup_state(temp: &Path) -> (AppState, PathBuf, PathBuf) {
    let dl_dir = temp.join("downloads");
    let portable_dir = temp.join("yezi-portable");
    std::fs::create_dir_all(&dl_dir).unwrap();

    let db = Database::open(temp.join("lifecycle.db")).unwrap();
    db.set_setting("download_dir", &dl_dir.to_string_lossy())
        .unwrap();
    db.set_setting("portable_dir", &portable_dir.to_string_lossy())
        .unwrap();

    let state = AppState::test_with_dir(db, CatalogService::new_empty(), temp.to_owned());
    (state, dl_dir, portable_dir)
}

#[cfg(unix)]
#[tokio::test]
async fn scanner_mac_bundle_xml_and_binary_shell_requests_normalize_without_removal_grant() {
    use crate::scanner::{AppScanner, ImportAppRequest};
    use std::fs;
    let catalog: yezi_model::CatalogItem = serde_json::from_value(serde_json::json!({
        "id":"acme/palette","name":"Palette","owner":"acme","repo":"palette",
        "icon":"","icon_bg":"","description":"","category":"test","category_name":"test",
        "platforms":[],"aliases":[],"default_version":"9.0","license":"",
        "stars":0,"forks":0,"is_verified":false
    }))
    .unwrap();
    let request: ImportAppRequest = serde_json::from_str(include_str!(
        "../tests/fixtures/048_macos_import_request.json"
    ))
    .unwrap();
    let test_program = request.install_path.as_deref().unwrap();
    for plist in [
        include_bytes!("../tests/fixtures/048_palette_xml.plist").as_slice(),
        include_bytes!("../tests/fixtures/048_palette_binary.plist").as_slice(),
    ] {
        let temp = yezi_net::test_support::private_tempdir();
        let applications = temp.path().join("Applications");
        let bundle = applications.join("My Palette.app");
        let helper = bundle.join("Contents/Helpers/Nested.app");
        let entry = temp.path().join(test_program.trim_start_matches('/'));
        for path in [&bundle, &helper] {
            fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
            fs::write(path.join("Contents/Info.plist"), plist).unwrap();
            fs::write(path.join("Contents/MacOS/palette"), b"never executed").unwrap();
        }
        let unrelated = bundle.join("Contents/MacOS/auxiliary");
        fs::write(&unrelated, b"auxiliary").unwrap();
        let scan = yezi_scanner::macos::scan_applications(&[applications]);
        let results = AppScanner::match_unmanaged(&scan, std::slice::from_ref(&catalog), []);
        assert_eq!(results.len(), 1, "{results:?}");
        let choice = results.into_iter().next().unwrap();
        assert_eq!(choice.catalog_id, request.app_id);
        assert_eq!(choice.local_version, request.version);
        assert_eq!(choice.scanned.install_location.as_deref(), bundle.to_str());
        assert_eq!(choice.resolved_executable_path.as_deref(), entry.to_str());
        let (state, _, _) = setup_state(temp.path());
        let state = Arc::new(state);
        for invalid in [
            unrelated,
            helper.clone(),
            helper.join("Contents/MacOS/palette"),
        ] {
            let mut reject = request.clone();
            reject.install_path = Some(invalid.to_string_lossy().into_owned());
            assert!(crate::services::scanner::import_matched_apps_on(
                state.clone(),
                vec![reject],
                true
            )
            .await
            .is_err());
            assert!(state
                .db()
                .unwrap()
                .get_managed_record(&request.app_id)
                .unwrap()
                .is_none());
        }
        let mut selected = request.clone();
        selected.install_path = choice.resolved_executable_path;
        assert_eq!(
            crate::services::scanner::import_matched_apps_on(state, vec![selected], true)
                .await
                .unwrap(),
            1
        );
        let (reopened, _, _) = setup_state(temp.path());
        let db = reopened.db().unwrap();
        let stored = db.get_managed_record(&request.app_id).unwrap().unwrap();
        assert_eq!(Path::new(&stored.install_path), bundle);
        assert_eq!(stored.install_method, "system_import");
        assert_eq!(stored.install_scope, Some(InstallScope::ExternalInplace));
        assert_eq!(stored.version, request.version);
        assert!(stored.uninstall_command.is_none());
        let instance = db.installation(&stored.app_id).unwrap();
        assert!(instance.file_proof.is_none() && instance.removal_grant.is_none());
        assert!(helper.join("Contents/MacOS/palette").is_file());
    }
}

// No package or installation is executed here. Exercise the actual loopback Release,
// current installed row, planner, checksum manifest and transfer that precede deployment.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn release_http_keeps_six_installed_layouts_on_their_own_artifact() {
    use crate::installer::download::{download_only, select_download_asset_with_plan};
    let linux = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    let windows = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let system = |kind| InstalledLayout::SystemInstaller {
        kind_hint: Some(kind),
        install_path: PathBuf::from("fixture"),
        has_uninstaller: true,
    };
    for (host, layout, correct, crossed, method) in [
        (
            windows,
            system(AssetKind::Msi),
            "studio-2.0-windows-x64.msi",
            "studio-setup-2.0-windows-x64.exe",
            "msi",
        ),
        (
            windows,
            InstalledLayout::ExternalSingleBinary {
                binary_path: PathBuf::from("studio.exe"),
                parent_is_shared: true,
            },
            "studio-2.0-windows-x64.exe",
            "studio-2.0-windows-x64.msi",
            "portable_binary",
        ),
        (
            windows,
            system(AssetKind::SetupExe),
            "studio-2.0-windows-x64.msixbundle",
            "studio-setup-2.0-windows-x64.exe",
            "setup_exe",
        ),
        (
            linux,
            system(AssetKind::Deb),
            "studio_2.0_amd64.deb",
            "studio-2.0-linux-x86_64.rpm",
            "deb",
        ),
        (
            linux,
            system(AssetKind::Rpm),
            "studio-2.0-linux-x86_64.rpm",
            "studio_2.0_amd64.deb",
            "rpm",
        ),
        (
            linux,
            InstalledLayout::LinuxAppImage {
                file_path: PathBuf::from("studio.AppImage"),
                is_yezi_managed: true,
            },
            "studio-2.0-linux-x86_64.AppImage",
            "studio-2.0-linux-x86_64.rpm",
            "appimage",
        ),
    ] {
        let temp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(temp.path());
        let id = "acme/studio";
        let old = correct.replace("2.0", "1.0");
        seed_installed(
            &state,
            InstalledApp {
                app_id: id.into(),
                app_name: "Studio".into(),
                version: "1.0".into(),
                version_source: VersionSource::Auto,
                installed_at: 1,
                install_method: method.into(),
                install_scope: None,
                install_path: "fixture".into(),
                asset_name: old.clone(),
                asset_sha256: sha256_hex(b"previous"),
                uninstall_command: None,
                icon: None,
                icon_bg: None,
            },
        );
        let other = correct.replace("studio", "viewer");
        let bad_arch = correct
            .replace("x64", "arm64")
            .replace("x86_64", "aarch64")
            .replace("amd64", "arm64");
        let data = correct.as_bytes().to_vec();
        let log = RequestLog::default();
        let server = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0",
                assets: vec![
                    (&other, 8_000_000, b"wrong product".to_vec(), true),
                    (&bad_arch, 8_000_000, b"wrong arch".to_vec(), true),
                    (crossed, 8_000_000, b"wrong layout".to_vec(), true),
                    (correct, 8_000_000, data.clone(), true),
                ],
            },
            Some(log.clone()),
            false,
        )
        .await;
        let source = SourcesHost {
            state: &state,
            system_tools: true,
            sources: DetailSources {
                github_api_base: Some(&server.base),
                forge: None,
            },
        };
        if method == "rpm" {
            let no_tools = SourcesHost {
                state: &state,
                system_tools: false,
                sources: DetailSources {
                    github_api_base: Some(&server.base),
                    forge: None,
                },
            };
            let error = select_download_asset_with_plan(
                &no_tools,
                id,
                InstallMode::Update,
                &layout,
                Some(correct),
                host,
            )
            .await
            .unwrap_err();
            assert!(error.contains("系统包管理器更新此 RPM"), "{error}");
        }
        let matrix = async {
            // An explicit choice of another product or packaging family for
            // this OS is honoured (including switching between MSIX and Setup
            // EXE); only an unusable architecture is refused.
            let result = select_download_asset_with_plan(
                &source,
                id,
                InstallMode::Update,
                &layout,
                Some(bad_arch.as_str()),
                host,
            )
            .await;
            assert!(
                result.is_err(),
                "unexpected {bad_arch} for {old}: {result:?}"
            );
            for explicit_choice in [other.as_str(), crossed] {
                let (_, chosen) = select_download_asset_with_plan(
                    &source,
                    id,
                    InstallMode::Update,
                    &layout,
                    Some(explicit_choice),
                    host,
                )
                .await
                .unwrap_or_else(|e| panic!("explicit {explicit_choice} for {old}: {e}"));
                assert_eq!(chosen.name, explicit_choice);
            }
            assert!(!log
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.starts_with("GET /dl/") && !s.starts_with("GET /dl/SHA256SUMS ")));
            for explicit in [None, Some(correct)] {
                let (_, asset) = select_download_asset_with_plan(
                    &source,
                    id,
                    InstallMode::Update,
                    &layout,
                    explicit,
                    host,
                )
                .await
                .unwrap_or_else(|e| panic!("{old} -> {correct} ({explicit:?}): {e}"));
                assert_eq!(asset.name, correct);
                assert_eq!(asset.sha256.as_deref(), Some(sha256_hex(&data).as_str()));
            }
            let result = download_only(&EventHub::new(16), &source, id, Some(correct))
                .await
                .unwrap();
            assert!(result.verified);
            assert_eq!(result.sha256, sha256_hex(&data));
            assert_eq!(std::fs::read(result.file_path).unwrap(), data);
        };
        PRIVATE_RPM_TRANSACTIONS
            .scope(true, FIXTURE_APPX_DEPLOYMENT.scope(true, matrix))
            .await;
        let payloads: Vec<_> = log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| r.lines().next()?.split_whitespace().nth(1))
            .filter(|p| p.starts_with("/dl/") && *p != "/dl/SHA256SUMS")
            .map(str::to_owned)
            .collect();
        assert_eq!(payloads, [format!("/dl/{correct}")]);
    }
}

// A scanner import has no release file name. Automatic update must still
// select the host's installer instead of reporting that none exists, and a
// renamed release line must not empty the candidate set either.
#[tokio::test]
async fn automatic_update_selects_compatible_asset_for_imports_and_renamed_releases() {
    use crate::installer::download::select_download_asset_with_plan;
    for (method, previous, assets, expected) in [
        (
            "system_import",
            "system_detected",
            vec![
                "T3-Code-0.1.17-arm64.exe",
                "T3-Code-0.1.17-x64.exe",
                "T3-Code-0.1.17-x64.exe.blockmap",
                "latest.yml",
            ],
            "T3-Code-0.1.17-x64.exe",
        ),
        (
            "setup_exe",
            "T3-Setup-0.1.0.exe",
            vec!["T3Studio-0.1.17-x64.exe"],
            "T3Studio-0.1.17-x64.exe",
        ),
        (
            "setup_exe",
            "T3-Code-0.1.0-x64.exe",
            vec!["Viewer-0.1.17-x64.exe", "T3-Code-0.1.17-x64.exe"],
            "T3-Code-0.1.17-x64.exe",
        ),
    ] {
        let temp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(temp.path());
        let id = "acme/t3code";
        seed_installed(
            &state,
            InstalledApp {
                app_id: id.into(),
                app_name: "T3 Code".into(),
                version: "0.1.0".into(),
                version_source: VersionSource::Auto,
                installed_at: 1,
                install_method: method.into(),
                install_scope: Some(crate::models::InstallScope::SystemInstaller),
                install_path: r"C:\Users\u\AppData\Local\Programs\T3 Code\T3 Code.exe".into(),
                asset_name: previous.into(),
                asset_sha256: "system_verified".into(),
                uninstall_command: Some(
                    r#""C:\Users\u\AppData\Local\Programs\T3 Code\Uninstall T3 Code.exe""#.into(),
                ),
                icon: None,
                icon_bg: None,
            },
        );
        let server = start_mock_github(MockReleaseSpec {
            tag_name: "v0.1.17",
            assets: assets
                .iter()
                .map(|name| (*name, 417_800_000, name.as_bytes().to_vec(), true))
                .collect(),
        })
        .await;
        let source = SourcesHost {
            state: &state,
            system_tools: false,
            sources: DetailSources {
                github_api_base: Some(&server.base),
                forge: None,
            },
        };
        let layout = InstalledLayout::SystemInstaller {
            kind_hint: None,
            install_path: PathBuf::from(r"C:\Users\u\AppData\Local\Programs\T3 Code\T3 Code.exe"),
            has_uninstaller: true,
        };
        let (_, asset) = select_download_asset_with_plan(
            &source,
            id,
            InstallMode::Update,
            &layout,
            None,
            win_host(),
        )
        .await
        .unwrap_or_else(|e| panic!("{previous}: {e}"));
        assert_eq!(asset.name, expected, "{previous}");
    }
}

fn win_host() -> TargetHost {
    TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64)
}

fn seed_installed(state: &AppState, app: InstalledApp) {
    state.db().unwrap().save_installed_app(&app).unwrap();
}

// Model a previous explicit file binding, never infer ownership from the asset checksum.
fn bind_external_fixture(state: &AppState, path: &Path) {
    let proof = crate::installer::single_file::proof(path).unwrap();
    let db = state.db().unwrap();
    assert_eq!(db.exec_write("UPDATE installation_instances SET layout='single_file',ownership='external',file_proof=?1 WHERE app_id='acme/jbgit'",[proof]).unwrap(),1);
}

#[tokio::test]
async fn e2e_jbgit_single_exe_update_in_shared_bin_and_uninstall_guard() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let shared_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let jbgit_exe = shared_bin.join("jbgit.exe");
    let rg_exe = shared_bin.join("rg.exe");
    let v1_bytes = synthetic_pe(3, b"jbgit-v1.0.0");
    let rg_bytes = synthetic_pe(3, b"ripgrep-sibling");
    std::fs::write(&jbgit_exe, &v1_bytes).unwrap();
    std::fs::write(&rg_exe, &rg_bytes).unwrap();

    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: None,
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-windows-amd64.exe".to_string(),
            asset_sha256: sha256_hex(&v1_bytes),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    bind_external_fixture(&state, &jbgit_exe);
    let v2_cli = synthetic_pe(3, b"jbgit-v2.0.0-cli");
    let v2_setup = synthetic_pe(2, b"NullsoftInst");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![
            ("jbgit-setup.exe", 5_000_000, v2_setup, true),
            ("jbgit-windows-amd64.exe", 2_000_000, v2_cli.clone(), true),
            ("jbgit-linux-amd64", 2_000_000, b"elf".to_vec(), true),
        ],
    })
    .await;

    let sources = DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    let req = InstallRequest {
        app_id: "acme/jbgit".to_string(),
        asset_name: None,
        custom_install_dir: None,
        binding_token: None,
        allow_unverified: false,
        mode: InstallMode::Update,
        ..Default::default()
    };

    let updated = install_or_update_with_sources(None, &state, sources, req, win_host())
        .await
        .expect("in-place single .exe update must succeed");

    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v2_cli);
    assert_eq!(std::fs::read(&rg_exe).unwrap(), rg_bytes);
    assert!(
        !portable_dir.exists(),
        "external in-place update must not create yezi portable directory"
    );
    assert_eq!(
        PathBuf::from(&updated.install_path),
        jbgit_exe,
        "install_path and exact filename must be preserved"
    );
    assert_eq!(updated.install_scope, Some(InstallScope::ExternalInplace));
    assert_eq!(updated.version, "2.0.0");

    let persisted = state
        .db()
        .unwrap()
        .get_installed_app("acme/jbgit")
        .unwrap()
        .expect("db row persisted");
    assert_eq!(persisted.install_path, updated.install_path);
    assert_eq!(persisted.install_scope, Some(InstallScope::ExternalInplace));
    assert_eq!(persisted.version, "2.0.0");

    let uninstall_err = InstallEngine::uninstall(&state, "acme/jbgit")
        .await
        .expect_err("uninstall must refuse deleting shared external directory");
    let uninstall_msg = uninstall_err.to_string();
    assert!(
        uninstall_msg.contains("官方卸载程序") || uninstall_msg.contains("从列表移除"),
        "unexpected uninstall error: {uninstall_msg}"
    );
    assert!(jbgit_exe.is_file());
    assert!(rg_exe.is_file());
}

#[cfg(any(all(windows, target_arch = "x86_64"), target_os = "linux"))]
mod consent_regressions {
    use super::*;
    use crate::services::{
        apply_action, preview_action, preview_file_consent, tool_options, uninstall_reviewed,
        LifecycleAction::{AllowRemoval, BindFile, RevokeRemoval},
        UninstallOutcome,
    };
    const ID: &str = "acme/tool";

    fn external(root: &Path, dir: &str) -> (Arc<AppState>, PathBuf) {
        let (state, _, _) = setup_state(root);
        let folder = dir.split('/').fold(root.to_owned(), |p, part| p.join(part));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(if cfg!(windows) { "tool.exe" } else { "tool" });
        #[cfg(windows)]
        std::fs::write(&path, synthetic_cli_with_import("VCRUNTIME140.dll")).unwrap();
        #[cfg(target_os = "linux")]
        std::fs::copy("/usr/bin/true", &path).unwrap();
        let app = serde_json::from_value(serde_json::json!({
            "app_id":ID, "app_name":"Tool", "version":"1", "installed_at":1,
            "install_method":"system_import", "install_scope":"external_inplace",
            "install_path":path, "asset_name":"", "asset_sha256":""
        }))
        .unwrap();
        seed_installed(&state, app);
        (Arc::new(state), path)
    }

    #[tokio::test]
    async fn removal_only_survives_cancel_without_creating_a_binding() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "bin");
        let grant = preview_file_consent(&state, ID.into(), AllowRemoval)
            .await
            .unwrap()
            .unwrap();
        apply_action(&state, grant.token).await.unwrap();
        let UninstallOutcome::Confirm {
            token,
            external_single_file: true,
            ..
        } = uninstall_reviewed(&state, ID.into(), None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(crate::services::revoke_review(&state, token));
        let request = InstallRequest {
            app_id: ID.into(),
            mode: InstallMode::Update,
            ..Default::default()
        };
        let err = crate::services::install_app(&state, request)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("升级凭据"), "{err}");
        assert!(path.exists());
        assert!(preview_file_consent(&state, ID.into(), AllowRemoval)
            .await
            .unwrap()
            .is_none());
        assert!(preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .is_some());
        let revoke = preview_action(&state, ID.into(), RevokeRemoval)
            .await
            .unwrap();
        apply_action(&state, revoke.token).await.unwrap();
        let row = state.db().unwrap().installation(ID).unwrap();
        assert!(row.file_proof.is_none() && row.removal_grant.is_none());
        assert_eq!(
            tool_options(&state, ID.into()).await.unwrap().actions,
            [BindFile]
        );
        for action in [BindFile, AllowRemoval] {
            assert!(preview_file_consent(&state, ID.into(), action)
                .await
                .unwrap()
                .is_some());
        }
    }

    #[tokio::test]
    async fn protected_layout_blocks_manual_automatic_and_previously_bound_paths() {
        for dir in ["工具.app/Contents/MacOS", "Tool"] {
            let tmp = yezi_net::test_support::private_tempdir();
            let (state, path) = external(tmp.path(), dir);
            std::fs::write(path.with_file_name("resources.dat"), b"required").unwrap();
            std::fs::copy(&path, path.with_file_name("helper.exe")).unwrap();
            assert!(tool_options(&state, ID.into())
                .await
                .unwrap()
                .actions
                .is_empty());
            for action in [BindFile, AllowRemoval] {
                assert!(preview_file_consent(&state, ID.into(), action)
                    .await
                    .unwrap()
                    .is_none());
                assert!(preview_action(&state, ID.into(), action).await.is_err());
            }
            let proof = crate::installer::single_file::proof(&path).unwrap();
            state.db().unwrap().exec_write("UPDATE installation_instances SET layout='single_file',ownership='external',file_proof=?1,removal_grant=?1 WHERE app_id=?2",[&proof,ID]).unwrap();
            assert!(preview_file_consent(&state, ID.into(), AllowRemoval)
                .await
                .is_err());
            assert!(uninstall_reviewed(&state, ID.into(), None, false)
                .await
                .is_err());
            assert_eq!(
                tool_options(&state, ID.into()).await.unwrap().actions,
                [RevokeRemoval]
            );
            assert!(path.exists());
        }
    }

    #[tokio::test]
    async fn removal_grant_alone_can_only_isolate_the_reviewed_file() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "bin");
        let sibling = path.with_file_name("other");
        std::fs::write(&sibling, b"keep").unwrap();
        let grant = preview_file_consent(&state, ID.into(), AllowRemoval)
            .await
            .unwrap()
            .unwrap();
        apply_action(&state, grant.token).await.unwrap();
        let UninstallOutcome::Confirm {
            token,
            external_single_file: true,
            ..
        } = uninstall_reviewed(&state, ID.into(), None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        let outcome = uninstall_reviewed(&state, ID.into(), Some(token), false)
            .await
            .unwrap();
        assert!(matches!(outcome, UninstallOutcome::Done { .. }));
        assert!(!path.exists());
        assert_eq!(std::fs::read(sibling).unwrap(), b"keep");
    }

    #[tokio::test]
    async fn other_actions_or_manual_previews_cannot_start_updates() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "bin");
        for action in [BindFile, AllowRemoval] {
            let plan = preview_action(&state, ID.into(), action).await.unwrap();
            let req = InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                binding_token: Some(plan.token),
                ..Default::default()
            };
            let err = crate::services::install_app(&state, req).await.unwrap_err();
            assert!(err.to_string().contains("目标不符"), "{err}");
        }
        let row = state.db().unwrap().installation(ID).unwrap();
        assert!(row.file_proof.is_none() && row.removal_grant.is_none());
        assert!(path.exists());
    }

    #[tokio::test]
    async fn layout_is_rechecked_when_consuming_a_file_ticket() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "Tool");
        for action in [BindFile, AllowRemoval] {
            let plan = preview_action(&state, ID.into(), action).await.unwrap();
            let data = path.with_file_name("resources.dat");
            std::fs::write(&data, b"required").unwrap();
            assert!(apply_action(&state, plan.token).await.is_err());
            std::fs::remove_file(data).unwrap();
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[tokio::test]
    async fn binding_and_update_share_one_lock_and_never_replay_the_ticket() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "Tool");
        let plan = preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .unwrap();
        let (name, image) = if cfg!(windows) {
            ("tool-windows-amd64.exe", synthetic_pe(3, b"tool-v2"))
        } else {
            ("tool-linux-amd64", synthetic_elf())
        };
        let server = start_mock_github(MockReleaseSpec {
            tag_name: "2.0.0",
            assets: vec![(name, 2_000_000, image.clone(), true)],
        })
        .await;
        let sources = DetailSources {
            github_api_base: Some(&server.base),
            forge: None,
        };
        let request = InstallRequest {
            app_id: ID.into(),
            mode: InstallMode::Update,
            binding_token: Some(plan.token),
            ..Default::default()
        };
        let app = install_or_update_with_sources(
            None,
            &state,
            sources,
            request.clone(),
            TargetHost::current(),
        )
        .await
        .unwrap();
        assert_eq!(Path::new(&app.install_path), path);
        assert_eq!(std::fs::read(&path).unwrap(), image);
        assert!(install_or_update_with_sources(
            None,
            &state,
            sources,
            request,
            TargetHost::current()
        )
        .await
        .is_err());
        let row = state.db().unwrap().installation(ID).unwrap();
        assert!(row.file_proof.is_some() && row.removal_grant.is_none());
    }

    #[cfg(target_arch = "x86_64")]
    #[tokio::test]
    async fn legacy_shared_imports_remain_single_files_on_settings_and_backup_changes() {
        for backup in [false, true] {
            let tmp = yezi_net::test_support::private_tempdir();
            let (state, path) = external(tmp.path(), "mine");
            let dir = path.parent().unwrap();
            std::fs::write(dir.join("settings.json"), b"user").unwrap();
            state
                .db()
                .unwrap()
                .set_setting("shared_dir", &dir.to_string_lossy())
                .unwrap();
            let next = tmp.path().join("new-shared");
            if backup {
                let result = crate::services::import_user_data(
                    &state,
                    serde_json::json!({"version":1,"settings":{"shared_dir":next}}).to_string(),
                )
                .unwrap();
                assert_eq!(result.settings_applied, 1);
            } else {
                crate::services::save_setting(&state, "shared_dir".into(), String::new()).unwrap();
            }
            {
                let db = state.db().unwrap();
                let expected = if backup { next.to_str() } else { Some("") };
                assert_eq!(db.get_setting("shared_dir").unwrap().as_deref(), expected);
                assert_eq!(
                    db.shared_dir_for_install(Some(ID)).unwrap().as_deref(),
                    dir.to_str()
                );
            }
            assert!(preview_file_consent(&state, ID.into(), BindFile)
                .await
                .unwrap()
                .is_some());
        }
    }

    #[tokio::test]
    async fn an_imported_program_in_the_shared_directory_updates_only_its_own_file() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "yezi-apps/mine");
        let dir = path.parent().unwrap();
        let config = dir.join("settings.json");
        std::fs::write(&config, b"another program's settings").unwrap();
        // An ordinary folder with other files is not a standalone program.
        assert!(preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .is_none());
        state
            .db()
            .unwrap()
            .set_setting("shared_dir", &dir.to_string_lossy())
            .unwrap();
        // The shared directory can change between scanning and the first update.
        assert!(preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .is_some());
        let request = crate::scanner::ImportAppRequest {
            app_id: ID.into(),
            app_name: "Tool".into(),
            version: "1".into(),
            install_path: Some(path.to_string_lossy().into_owned()),
            installed_at: Some(1),
            uninstall_command: None,
            install_method: None,
            package_name: None,
            expected_link_target: None,
            deb_entry_choice: None,
        };
        crate::services::import_matched_apps(state.clone(), vec![request])
            .await
            .unwrap();
        state.db().unwrap().set_setting("shared_dir", "").unwrap();
        let (name, member, image) = if cfg!(windows) {
            (
                "tool-windows-amd64.zip",
                "tool.exe",
                synthetic_pe(3, b"tool-v2"),
            )
        } else {
            ("tool-linux-amd64.zip", "tool", synthetic_elf())
        };
        let original = std::fs::read(&path).unwrap();
        let with_library = start_mock_github(MockReleaseSpec {
            tag_name: "1.5.0",
            assets: vec![(
                name,
                2_000_000,
                make_zip_bytes(&[(member, &image), ("extra.dll", b"unrelated")]),
                true,
            )],
        })
        .await;
        let rejected = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&with_library.base),
                forge: None,
            },
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                ..Default::default()
            },
            TargetHost::current(),
        )
        .await
        .unwrap_err();
        assert!(
            rejected.to_string().contains("extra.dll") || rejected.to_string().contains("单文件"),
            "{rejected}"
        );
        assert!(!dir.join("extra.dll").exists());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let plan = preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .unwrap();
        let server = start_mock_github(MockReleaseSpec {
            tag_name: "2.0.0",
            assets: vec![(
                name,
                2_000_000,
                make_zip_bytes(&[(member, &image), ("README.md", b"readme")]),
                true,
            )],
        })
        .await;
        let app = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&server.base),
                forge: None,
            },
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                binding_token: Some(plan.token),
                ..Default::default()
            },
            TargetHost::current(),
        )
        .await
        .unwrap();
        assert_eq!(Path::new(&app.install_path), path);
        assert_eq!(std::fs::read(&path).unwrap(), image);
        assert_eq!(
            std::fs::read(&config).unwrap(),
            b"another program's settings"
        );
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 2);
        let db = state.db().unwrap();
        assert_eq!(
            db.shared_dir_for_install(Some(ID)).unwrap().as_deref(),
            dir.to_str()
        );
        db.remove_installed_app(ID).unwrap();
        assert_eq!(
            db.shared_dir_for_install(Some(ID)).unwrap().as_deref(),
            Some("")
        );
    }

    #[tokio::test]
    async fn update_binding_rejects_replaced_instances_even_without_a_new_preview() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "bin");
        let (other, _, _) = setup_state(tmp.path());
        let token = preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .unwrap()
            .token;
        let original = other.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        other.db().unwrap().remove_installed_app(ID).unwrap();
        seed_installed(&other, original);
        let req = InstallRequest {
            app_id: ID.into(),
            binding_token: Some(token),
            mode: InstallMode::Update,
            ..Default::default()
        };
        let err = crate::services::install_app(&state, req).await.unwrap_err();
        assert!(err.to_string().contains("重新确认"), "{err}");
        assert!(state
            .db()
            .unwrap()
            .installation(ID)
            .unwrap()
            .file_proof
            .is_none());
        assert!(path.exists());
    }

    #[tokio::test]
    async fn another_runtime_reinstall_cannot_receive_a_delayed_binding() {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, path) = external(tmp.path(), "bin");
        let (other, _, _) = setup_state(tmp.path());
        let token = preview_file_consent(&state, ID.into(), BindFile)
            .await
            .unwrap()
            .unwrap()
            .token;
        let app = other.db().unwrap().get_installed_app(ID).unwrap().unwrap();
        other.db().unwrap().remove_installed_app(ID).unwrap();
        seed_installed(&other, app);
        let other = Arc::new(other);
        let fresh = preview_action(&other, ID.into(), BindFile).await.unwrap();
        apply_action(&other, fresh.token).await.unwrap();
        let before = other.db().unwrap().installation(ID).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let req = InstallRequest {
            app_id: ID.into(),
            binding_token: Some(token),
            mode: InstallMode::Update,
            ..Default::default()
        };
        for _ in 0..2 {
            let err = crate::services::install_app(&state, req.clone())
                .await
                .unwrap_err();
            assert!(err.to_string().contains("失效"), "{err}");
        }
        assert_eq!(other.db().unwrap().installation(ID).unwrap(), before);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn e2e_external_program_beside_a_private_runtime_binds_and_removes_only_itself() {
    use crate::services::{apply_action, uninstall_reviewed, LifecycleAction, UninstallOutcome};
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let state = Arc::new(state);
    let id = "acme/tool";
    let dir = tmp.path().join("tools");
    std::fs::create_dir(&dir).unwrap();
    let exe = dir.join("tool.exe");
    let image = synthetic_cli_with_import("VCRUNTIME140.dll");
    std::fs::write(&exe, &image).unwrap();
    let runtime = dir.join("vcruntime140.DLL");
    std::fs::write(dir.join("msvcp140.dll"), b"not imported").unwrap();
    seed_installed(
        &state,
        InstalledApp {
            app_id: id.into(),
            app_name: "Tool".into(),
            version: "1".into(),
            version_source: VersionSource::Auto,
            installed_at: 1,
            install_method: "system_import".into(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: exe.to_string_lossy().into_owned(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );
    let options = || crate::services::tool_options(&state, id.into());
    let initial = options().await.unwrap();
    assert!(!initial.terminal);
    assert_eq!(initial.actions, [LifecycleAction::BindFile]);
    let consent = |action| crate::services::preview_file_consent(&state, id.into(), action);
    assert!(consent(LifecycleAction::PathAdd).await.is_err());
    // A private runtime beside an imported program does not block binding.
    std::fs::write(&runtime, b"app-local").unwrap();
    let preview = consent(LifecycleAction::BindFile).await.unwrap().unwrap();
    apply_action(&state, preview.token).await.unwrap();
    let bound = state.db().unwrap().installation(id).unwrap();
    assert_eq!(bound.layout, "single_file");
    assert!(bound.removal_grant.is_none());

    let available = options().await.unwrap();
    assert!(available.terminal);
    assert!(available.actions.is_empty());
    assert!(consent(LifecycleAction::BindFile).await.unwrap().is_none());
    let cancelled = consent(LifecycleAction::AllowRemoval)
        .await
        .unwrap()
        .unwrap();
    assert!(crate::services::revoke_review(
        &state,
        cancelled.token.clone()
    ));
    assert!(apply_action(&state, cancelled.token).await.is_err());
    assert_eq!(state.db().unwrap().installation(id).unwrap(), bound);
    let grant = consent(LifecycleAction::AllowRemoval)
        .await
        .unwrap()
        .unwrap();
    apply_action(&state, grant.token).await.unwrap();
    assert!(exe.exists());
    assert!(consent(LifecycleAction::AllowRemoval)
        .await
        .unwrap()
        .is_none());
    assert!(consent(LifecycleAction::BindFile).await.unwrap().is_none());
    assert_eq!(
        options().await.unwrap().actions,
        [LifecycleAction::RevokeRemoval]
    );
    let UninstallOutcome::Confirm {
        token,
        external_single_file: true,
        ..
    } = uninstall_reviewed(&state, id.into(), None, false)
        .await
        .unwrap()
    else {
        panic!("external removal requires confirmation");
    };
    let unchanged = options().await.unwrap();
    assert!(unchanged.terminal);
    assert_eq!(unchanged.actions, [LifecycleAction::RevokeRemoval]);
    uninstall_reviewed(&state, id.into(), Some(token), false)
        .await
        .unwrap();
    assert!(!exe.exists());
    // Only the granted program is removed; the runtime and its neighbour stay.
    assert_eq!(std::fs::read(&runtime).unwrap(), b"app-local");
    assert_eq!(
        std::fs::read(dir.join("msvcp140.dll")).unwrap(),
        b"not imported"
    );
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
}

#[tokio::test]
async fn e2e_jbgit_single_exe_update_from_zip_in_shared_bin() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let shared_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let jbgit_exe = shared_bin.join("jbgit.exe");
    let rg_exe = shared_bin.join("rg.exe");
    let v1_bytes = synthetic_cli_with_import("MSVCP140.dll");
    let rg_bytes = synthetic_pe(3, b"rg-sibling");
    std::fs::write(&jbgit_exe, &v1_bytes).unwrap();
    std::fs::write(&rg_exe, &rg_bytes).unwrap();

    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-1.0.0-win64.zip".to_string(),
            asset_sha256: sha256_hex(&v1_bytes),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    bind_external_fixture(&state, &jbgit_exe);
    let v2_cli = synthetic_cli_with_import("VCRUNTIME140.dll");
    let zip_bytes = make_zip_bytes(&[
        ("jbgit-2.0.0/jbgit.exe", &v2_cli),
        ("jbgit-2.0.0/README.md", b"# readme"),
        ("jbgit-2.0.0/LICENSE", b"license"),
    ]);

    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![("jbgit-2.0.0-win64.zip", 2_000_000, zip_bytes, true)],
    })
    .await;

    let sources = DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    let req = InstallRequest {
        app_id: "acme/jbgit".to_string(),
        asset_name: None,
        custom_install_dir: None,
        binding_token: None,
        allow_unverified: false,
        mode: InstallMode::Update,
        ..Default::default()
    };

    let original = state.db().unwrap().installation("acme/jbgit").unwrap();
    // A private runtime beside the program and a self-update since binding
    // are both the program's own business; the update replaces only jbgit.exe.
    let local = shared_bin.join("vcruntime140.dll");
    std::fs::write(&local, b"local runtime").unwrap();
    std::fs::write(&jbgit_exe, synthetic_cli_with_import("MSVCP140.dll")).unwrap();
    let updated = install_or_update_with_sources(None, &state, sources, req, win_host())
        .await
        .expect("single-binary extraction from ZIP into shared bin must succeed");

    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v2_cli);
    assert_eq!(std::fs::read(&local).unwrap(), b"local runtime");
    assert_eq!(std::fs::read_dir(&shared_bin).unwrap().count(), 3);
    let db = Database::open(tmp.path().join("lifecycle.db")).unwrap();
    let current = db.installation("acme/jbgit").unwrap();
    assert_eq!(current.generation, original.generation + 1);
    assert_eq!(current.ownership, "external");
    assert!(current.file_proof.unwrap().contains(&sha256_hex(&v2_cli)));
    assert!(
        !shared_bin.join("README.md").exists(),
        "README.md from ZIP must not pollute shared bin directory"
    );
    assert_eq!(std::fs::read(&rg_exe).unwrap(), rg_bytes);
    assert!(!portable_dir.exists());
    assert_eq!(PathBuf::from(&updated.install_path), jbgit_exe);
}

#[tokio::test]
async fn e2e_external_dedicated_dir_overlay_preserves_user_data() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let app_dir = tmp.path().join("MyApps").join("jbgit");
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    let jbgit_exe = app_dir.join("jbgit.exe");
    let config_yaml = app_dir.join("config.yaml");
    let history_db = app_dir.join("data").join("history.db");

    std::fs::write(&jbgit_exe, synthetic_pe(3, b"jbgit-v1")).unwrap();
    std::fs::write(&config_yaml, b"user: alice\ntheme: dark\n").unwrap();
    std::fs::write(&history_db, b"sqlite-history-bytes").unwrap();

    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "portable_zip".to_string(),
            install_scope: None,
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-1.0.0-win64.zip".to_string(),
            asset_sha256: "0".repeat(64),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    let v2_cli = synthetic_pe(3, b"jbgit-v2-overlay");
    let helper_dll = b"MZ-helper-v2";
    let zip_bytes = make_zip_bytes(&[
        ("jbgit-2.0.0/jbgit.exe", &v2_cli),
        ("jbgit-2.0.0/helper.dll", helper_dll),
    ]);

    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![("jbgit-2.0.0-win64.zip", 2_000_000, zip_bytes, true)],
    })
    .await;

    let sources = DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    let req = InstallRequest {
        app_id: "acme/jbgit".to_string(),
        asset_name: None,
        custom_install_dir: None,
        binding_token: None,
        allow_unverified: false,
        mode: InstallMode::Update,
        ..Default::default()
    };

    let updated = install_or_update_with_sources(None, &state, sources, req, win_host())
        .await
        .expect("external dedicated directory overlay must succeed");

    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v2_cli);
    assert_eq!(
        std::fs::read(app_dir.join("helper.dll")).unwrap(),
        helper_dll
    );
    assert_eq!(
        std::fs::read(&config_yaml).unwrap(),
        b"user: alice\ntheme: dark\n"
    );
    assert_eq!(std::fs::read(&history_db).unwrap(), b"sqlite-history-bytes");
    assert_eq!(updated.install_scope, Some(InstallScope::ExternalInplace));
    assert!(!portable_dir.exists());
    // The replaced program was only kept until the update was recorded.
    assert!(parked_slots(app_dir.parent().unwrap()).is_empty());
}

fn parked_slots(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".yezi-"))
        .collect()
}

async fn portable_release(app_id: &str, tag: &str, files: &[(&str, &[u8])]) -> TestServer {
    let name = format!("{}-{tag}-win64.zip", app_id.rsplit('/').next().unwrap());
    start_mock_github(MockReleaseSpec {
        tag_name: tag,
        assets: vec![(&name, 2_000_000, make_zip_bytes(files), true)],
    })
    .await
}

async fn install_portable(
    state: &AppState,
    srv: &TestServer,
    app_id: &str,
    mode: InstallMode,
) -> crate::AppResult<InstalledApp> {
    install_or_update_with_sources(
        None,
        state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.into(),
            mode,
            ..Default::default()
        },
        win_host(),
    )
    .await
}

async fn remove_reviewed(state: &AppState, app_id: &str) {
    use crate::installer::leftovers::Outcome;
    let Outcome::Confirm { token, .. } =
        InstallEngine::uninstall_reviewed(state, app_id, None, false)
            .await
            .unwrap()
    else {
        panic!("removal needs a confirmation")
    };
    let removed = InstallEngine::uninstall_reviewed(state, app_id, Some(token), false)
        .await
        .unwrap();
    assert!(matches!(removed, Outcome::Done { .. }), "{removed:?}");
}

#[tokio::test]
async fn changing_the_shared_directory_never_invalidates_a_package_receipt() {
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let dir = temp.path().join("mine");
    let id = "acme/packaged";
    let app: InstalledApp = serde_json::from_value(serde_json::json!({
        "app_id": id, "app_name": "Packaged", "version": "1.0.0", "installed_at": 1,
        "install_method": "system_import", "install_scope": "external_inplace",
        "install_path": dir.join("tool"), "asset_name": "", "asset_sha256": ""
    }))
    .unwrap();
    seed_installed(&state, app.clone());
    let bound = {
        let db = state.db().unwrap();
        crate::installer::managed::save_receipt(&db, &app, "package proof").unwrap();
        db.installation(id).unwrap()
    };
    crate::services::save_setting(&state, "shared_dir".into(), dir.display().to_string()).unwrap();
    let next = temp.path().join("another");
    crate::services::import_user_data(
        &state,
        serde_json::json!({"version":1,"settings":{"shared_dir":next}}).to_string(),
    )
    .unwrap();
    let db = state.db().unwrap();
    assert_eq!(
        db.get_setting("shared_dir").unwrap().as_deref(),
        next.to_str()
    );
    assert_eq!(db.installation(id).unwrap(), bound);
    assert!(db.record_exists("SELECT 1 FROM receipt_bindings JOIN installation_instances USING(app_id,installation_id,generation) WHERE app_id=?1", [id]).unwrap());
    assert_eq!(
        db.shared_dir_for_install(Some(id)).unwrap().as_deref(),
        next.to_str()
    );
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn a_reimported_portable_single_file_can_be_rebound_without_directory_rights() {
    use crate::services::{preview_file_consent, LifecycleAction::BindFile};
    const ID: &str = "acme/tool";
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let state = Arc::new(state);
    let old = synthetic_pe(3, b"v1");
    let first = portable_release(ID, "1.0.0", &[("tool.exe", &old)]).await;
    let row = install_portable(&state, &first, ID, InstallMode::Install)
        .await
        .unwrap();
    assert!(crate::services::unmanage_app(&state, ID.into()).unwrap());
    let path = Path::new(&row.install_path);
    let req = crate::scanner::ImportAppRequest {
        app_id: ID.into(),
        app_name: "Tool".into(),
        version: "1.0.0".into(),
        install_path: Some(row.install_path.clone()),
        installed_at: Some(1),
        uninstall_command: None,
        install_method: Some("portable_zip".into()),
        package_name: None,
        expected_link_target: None,
        deb_entry_choice: None,
    };
    crate::services::import_matched_apps(state.clone(), vec![req])
        .await
        .unwrap();
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(ID)
            .unwrap()
            .unwrap()
            .install_scope,
        Some(InstallScope::ExternalInplace)
    );
    let new = synthetic_pe(3, b"v2");
    let server = portable_release(ID, "2.0.0", &[("tool.exe", &new)]).await;
    assert!(install_portable(&state, &server, ID, InstallMode::Update)
        .await
        .is_err());
    assert_eq!(std::fs::read(path).unwrap(), old);
    let preview = preview_file_consent(&state, ID.into(), BindFile)
        .await
        .unwrap()
        .expect("single-file consent must be available");
    install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&server.base),
            forge: None,
        },
        InstallRequest {
            app_id: ID.into(),
            mode: InstallMode::Update,
            binding_token: Some(preview.token),
            ..Default::default()
        },
        win_host(),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(path).unwrap(), new);
    let installed = state.db().unwrap().installation(ID).unwrap();
    assert_eq!(installed.layout, "single_file");
    assert_eq!(installed.ownership, "external");
    assert!(installed.removal_grant.is_none());
}

#[tokio::test]
async fn a_portable_receipt_cannot_take_over_files_from_another_repository() {
    let first = yezi_net::test_support::private_tempdir();
    let second = yezi_net::test_support::private_tempdir();
    let (a, _, root) = setup_state(first.path());
    let (b, _, _) = setup_state(second.path());
    b.db()
        .unwrap()
        .set_setting("portable_dir", root.to_str().unwrap())
        .unwrap();
    let old_id = "acme/cli-motrix";
    let new_id = "acme-cli/motrix";
    let srv = portable_release(
        old_id,
        "1.0.0",
        &[
            ("motrix.exe", &synthetic_pe(3, b"old")),
            ("a.dll", b"only-a"),
        ],
    )
    .await;
    let old = install_portable(&a, &srv, old_id, InstallMode::Install)
        .await
        .unwrap();
    let crate::installer::leftovers::Outcome::Confirm { token, .. } =
        InstallEngine::uninstall_reviewed(&a, old_id, None, false)
            .await
            .unwrap()
    else {
        panic!("expected original uninstall preview")
    };
    let dir = root.join("acme-cli-motrix");
    std::fs::rename(&dir, root.join("moved")).unwrap();
    let image = synthetic_pe(3, b"other");
    let srv = portable_release(
        new_id,
        "1.0.0",
        &[("motrix.exe", &image), ("b.dll", b"only-b")],
    )
    .await;
    let other = install_portable(&b, &srv, new_id, InstallMode::Install)
        .await
        .unwrap();
    assert_eq!(other.install_path, old.install_path);
    let registered = b.db().unwrap().get_installed_app(new_id).unwrap().unwrap();

    let manifest = dir.join(".yezi-manifest.json");
    let original = std::fs::read(&manifest).unwrap();
    assert!(
        InstallEngine::uninstall_reviewed(&a, old_id, Some(token), false)
            .await
            .is_err()
    );
    let preview = InstallEngine::uninstall_reviewed(&a, old_id, None, false).await;
    assert!(preview.is_err(), "foreign uninstall preview: {preview:?}");
    let update = portable_release(
        old_id,
        "2.0.0",
        &[
            ("motrix.exe", &synthetic_pe(3, b"update")),
            ("a.dll", b"only-a"),
        ],
    )
    .await;
    assert!(install_portable(&a, &update, old_id, InstallMode::Update)
        .await
        .is_err());
    assert!(update.requests().is_empty());
    assert_eq!(std::fs::read(&manifest).unwrap(), original);
    assert_eq!(std::fs::read(dir.join("motrix.exe")).unwrap(), image);
    assert_eq!(std::fs::read(dir.join("b.dll")).unwrap(), b"only-b");
    assert_eq!(
        b.db().unwrap().get_installed_app(new_id).unwrap(),
        Some(registered)
    );
}

#[tokio::test]
async fn e2e_yezi_portable_dir_updates_and_uninstalls_after_the_app_rewrites_its_own_files() {
    if cfg!(target_os = "macos") {
        return; // user content migration needs an ACL check there
    }
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());
    let app_id = "e2eowner/selfmod";
    let v1 = synthetic_pe(3, b"selfmod-v1");
    let srv = portable_release(
        app_id,
        "1.0.0",
        &[
            ("selfmod.exe", v1.as_slice()),
            ("settings.ini", b"default"),
            ("plugin.dll", b"plugin-v1"),
            ("docs/readme.txt", b"docs"),
        ],
    )
    .await;
    install_portable(&state, &srv, app_id, InstallMode::Install)
        .await
        .unwrap();
    let dir = portable_dir.join("e2eowner-selfmod");

    // The application updates itself, rewrites its settings, patches a
    // bundled file, drops its docs and creates its own data.
    std::fs::write(dir.join("selfmod.exe"), synthetic_pe(3, b"selfmod-v1.5")).unwrap();
    std::fs::write(dir.join("settings.ini"), b"user choice").unwrap();
    std::fs::write(dir.join("plugin.dll"), b"plugin-patched").unwrap();
    std::fs::remove_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("user.dat"), b"user data").unwrap();

    let v2 = synthetic_pe(3, b"selfmod-v2");
    let srv = portable_release(
        app_id,
        "2.0.0",
        &[("selfmod.exe", v2.as_slice()), ("plugin.dll", b"plugin-v2")],
    )
    .await;
    let updated = install_portable(&state, &srv, app_id, InstallMode::Update)
        .await
        .expect("an application's own edits must not block its update");
    assert_eq!(updated.version, "2.0.0");
    assert_eq!(std::fs::read(dir.join("selfmod.exe")).unwrap(), v2);
    // The new release wins for files it ships; changed settings it no longer
    // ships are kept like any other user content.
    assert_eq!(std::fs::read(dir.join("plugin.dll")).unwrap(), b"plugin-v2");
    assert_eq!(
        std::fs::read(dir.join("settings.ini")).unwrap(),
        b"user choice"
    );
    assert_eq!(std::fs::read(dir.join("user.dat")).unwrap(), b"user data");
    assert!(!dir.join("docs").exists());
    assert!(parked_slots(&portable_dir).is_empty());

    std::fs::write(dir.join("selfmod.exe"), synthetic_pe(3, b"selfmod-v2.1")).unwrap();
    std::fs::remove_file(dir.join("plugin.dll")).unwrap();
    remove_reviewed(&state, app_id).await;
    assert!(!dir.join("selfmod.exe").exists());
    assert!(!dir.join(".yezi-manifest.json").exists());
    assert_eq!(
        std::fs::read(dir.join("settings.ini")).unwrap(),
        b"user choice"
    );
    assert_eq!(std::fs::read(dir.join("user.dat")).unwrap(), b"user data");
    assert!(state
        .db()
        .unwrap()
        .get_installed_app(app_id)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn e2e_portable_apps_in_other_folder_names_keep_updating_and_uninstall_cleanly() {
    if cfg!(target_os = "macos") {
        return; // user content migration needs an ACL check there
    }
    const ID: &str = "e2eowner/moved";
    let hashed = yezi_model::path_utils::hashed_dir_name(ID);
    let release = |tag: &'static str| async move {
        let program = synthetic_pe(3, tag.as_bytes());
        portable_release(
            ID,
            tag,
            &[("moved.exe", program.as_slice()), ("lib.dll", b"library")],
        )
        .await
    };
    for name in ["moved", hashed.as_str()] {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _dl, portable_dir) = setup_state(tmp.path());
        install_portable(&state, &release("1.0.0").await, ID, InstallMode::Install)
            .await
            .unwrap();
        // The same installation as recorded under a repository or hash name.
        let dir = portable_dir.join(name);
        std::fs::rename(portable_dir.join("e2eowner-moved"), &dir).unwrap();
        for (table, column) in [
            ("installed_apps", "install_path"),
            ("installation_instances", "file_proof"),
        ] {
            state
                .db()
                .unwrap()
                .exec_write(
                    &format!(
                        "UPDATE {table} SET {column}=replace({column},'e2eowner-moved',?1) WHERE app_id=?2"
                    ),
                    [name, ID],
                )
                .unwrap();
        }
        let updated = install_portable(&state, &release("2.0.0").await, ID, InstallMode::Update)
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(updated.version, "2.0.0");
        assert_eq!(Path::new(&updated.install_path), dir.join("moved.exe"));
        assert!(!portable_dir.join("e2eowner-moved").exists());

        std::fs::write(dir.join("settings.ini"), b"mine").unwrap();
        remove_reviewed(&state, ID).await;
        assert!(!dir.join("moved.exe").exists());
        assert_eq!(std::fs::read(dir.join("settings.ini")).unwrap(), b"mine");
    }
}

#[tokio::test]
async fn a_confirmed_batch_update_rechecks_the_version_before_download() {
    const ID: &str = "e2eowner/pinned";
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let v1 = synthetic_pe(3, b"one");
    let srv = portable_release(ID, "1.0.0", &[("pinned.exe", &v1), ("lib.dll", b"lib")]).await;
    let installed = install_portable(&state, &srv, ID, InstallMode::Install)
        .await
        .unwrap();
    let v3 = synthetic_pe(3, b"three");
    let srv = portable_release(ID, "3.0.0", &[("pinned.exe", &v3), ("lib.dll", b"lib")]).await;
    let update = |version: &str| {
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: ID.into(),
                mode: InstallMode::Update,
                expected_version: Some(version.into()),
                ..Default::default()
            },
            win_host(),
        )
    };
    let err = update("2.0.0").await.unwrap_err();
    assert!(err.to_string().contains("更新版本已变化"), "{err}");
    assert!(!srv
        .requests()
        .iter()
        .any(|line| line.contains("/dl/pinned")));
    assert_eq!(std::fs::read(&installed.install_path).unwrap(), v1);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(ID)
            .unwrap()
            .unwrap()
            .version,
        "1.0.0"
    );
    assert_eq!(update("3.0.0").await.unwrap().version, "3.0.0");
    assert_eq!(std::fs::read(&installed.install_path).unwrap(), v3);
}

#[tokio::test]
async fn e2e_reinstalling_next_to_leftover_settings_takes_the_next_number() {
    if cfg!(target_os = "macos") {
        return; // user content migration needs an ACL check there
    }
    const ID: &str = "e2eowner/again";
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());
    let program = synthetic_pe(3, b"again");
    let files: &[(&str, &[u8])] = &[("again.exe", &program), ("lib.dll", b"library")];
    let srv = portable_release(ID, "1.0.0", files).await;
    install_portable(&state, &srv, ID, InstallMode::Install)
        .await
        .unwrap();
    let first = portable_dir.join("e2eowner-again");
    std::fs::write(first.join("settings.ini"), b"mine").unwrap();
    remove_reviewed(&state, ID).await;

    let again = install_portable(&state, &srv, ID, InstallMode::Install)
        .await
        .unwrap();
    let second = portable_dir.join("e2eowner-again-2");
    assert_eq!(Path::new(&again.install_path), second.join("again.exe"));
    assert_eq!(std::fs::read(first.join("settings.ini")).unwrap(), b"mine");

    let state = Arc::new(state);
    assert!(crate::services::unmanage_app(&state, ID.into()).unwrap());
    let imported = crate::services::import_matched_apps(
        state.clone(),
        vec![crate::scanner::ImportAppRequest {
            app_id: ID.into(),
            app_name: "Again".into(),
            version: again.version.clone(),
            install_path: Some(again.install_path.clone()),
            uninstall_command: None,
            installed_at: None,
            install_method: Some("portable_zip".into()),
            package_name: None,
            expected_link_target: None,
            deb_entry_choice: None,
        }],
    )
    .await
    .unwrap();
    assert_eq!(imported, 1);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(ID)
            .unwrap()
            .unwrap()
            .install_scope,
        Some(InstallScope::YeziPortable)
    );

    let srv = portable_release(ID, "2.0.0", files).await;
    let updated = install_portable(&state, &srv, ID, InstallMode::Update)
        .await
        .unwrap();
    assert_eq!(updated.install_path, again.install_path);
    remove_reviewed(&state, ID).await;
    assert!(!second.join("again.exe").exists());
    assert_eq!(std::fs::read(first.join("settings.ini")).unwrap(), b"mine");
}

#[tokio::test]
async fn kept_backups_from_earlier_versions_are_deleted_and_marked() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());
    let stored = tmp.path().join("quarantine").join("op1");
    std::fs::create_dir_all(&stored).unwrap();
    std::fs::write(stored.join("app.exe"), b"old").unwrap();
    let orphan = tmp.path().join("backups").join("quarantine").join("orphan");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join("x"), b"x").unwrap();
    let slot = portable_dir.join(".yezi-portable-recovery-abc");
    std::fs::create_dir_all(slot.join("previous")).unwrap();
    std::fs::write(slot.join("previous").join("app.exe"), b"v1").unwrap();
    let unrelated = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&unrelated).unwrap();
    let row = |id: &str, status: &str, backup: &Path| {
        serde_json::json!({
            "id":id,"app_id":"demo/tool","name":"Tool","created":1,"target":"t",
            "backup":backup,"status":status
        })
        .to_string()
    };
    {
        let db = state.db().unwrap();
        db.save_uninstall_history("op1", "operation", &row("op1", "removed", &stored))
            .unwrap();
        db.save_uninstall_history(
            "prev",
            "previous",
            &row("prev", "available", &slot.join("previous")),
        )
        .unwrap();
        // A row naming a path outside any YeZi store is never acted on.
        db.save_uninstall_history("other", "operation", &row("other", "removed", &unrelated))
            .unwrap();
    }
    let state = std::sync::Arc::new(state);
    let report = crate::services::clear_kept_backups(&state).await.unwrap();
    assert_eq!((report.removed, report.failed), (2, 0));
    assert!(!tmp.path().join("quarantine").exists());
    assert!(!tmp.path().join("backups").join("quarantine").exists());
    assert!(!slot.exists());
    assert!(unrelated.exists());
    let history = crate::installer::leftovers::history(state.as_ref()).unwrap();
    for id in ["op1", "prev"] {
        let row = history.iter().find(|r| r.id == id).unwrap();
        assert_eq!(
            (row.status.as_str(), row.backup.as_deref()),
            ("deleted", None)
        );
    }
    assert!(history
        .iter()
        .any(|r| r.id == "other" && r.backup.is_some()));
}

#[tokio::test]
async fn kept_backup_cleanup_preserves_uncommitted_upgrades_and_refuses_linked_stores() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());
    // An in-flight upgrade writes kind='previous' with status='needs_review' before switching.
    let active_slot = portable_dir.join(".yezi-portable-recovery-live");
    let active_backup = active_slot.join("previous");
    std::fs::create_dir_all(&active_backup).unwrap();
    std::fs::write(active_backup.join("app.exe"), b"v1-live").unwrap();
    // A committed upgrade whose app lock is currently held must also be skipped.
    let locked_slot = portable_dir.join(".yezi-portable-recovery-locked");
    let locked_backup = locked_slot.join("previous");
    std::fs::create_dir_all(&locked_backup).unwrap();
    std::fs::write(locked_backup.join("app.exe"), b"v1-locked").unwrap();
    // A quarantine store replaced by a link/junction must never redirect deletion.
    let outside = tmp.path().join("outside-target");
    std::fs::create_dir_all(&outside).unwrap();
    let victim_dir = outside.join("op-linked");
    std::fs::create_dir_all(&victim_dir).unwrap();
    std::fs::write(victim_dir.join("keep.txt"), b"precious").unwrap();
    let quarantine_link = tmp.path().join("quarantine");
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &quarantine_link.display().to_string(),
                &outside.display().to_string(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &quarantine_link).unwrap();

    let row = |id: &str, app_id: &str, status: &str, backup: &Path| {
        serde_json::json!({
            "id":id,"app_id":app_id,"name":"Tool","created":1,"target":"t",
            "backup":backup,"status":status
        })
        .to_string()
    };
    {
        let db = state.db().unwrap();
        db.save_uninstall_history(
            "live-prev",
            "previous",
            &row("live-prev", "demo/live", "needs_review", &active_backup),
        )
        .unwrap();
        db.save_uninstall_history(
            "locked-prev",
            "previous",
            &row("locked-prev", "demo/locked", "available", &locked_backup),
        )
        .unwrap();
        db.save_uninstall_history(
            "linked-op",
            "operation",
            &row(
                "linked-op",
                "demo/linked",
                "removed",
                &quarantine_link.join("op-linked"),
            ),
        )
        .unwrap();
    }
    let state = std::sync::Arc::new(state);
    // Only committed records (locked-prev) or stored rows count; needs_review alone would not.
    assert!(crate::services::has_kept_backups(&state).await.unwrap());
    let _held = state.install_locks.try_acquire("demo/locked").unwrap();
    let report = crate::services::clear_kept_backups(&state).await.unwrap();
    assert_eq!(report.removed, 0);
    assert!(report.failed >= 2);
    // Uncommitted live upgrade rollback copy and history status are completely untouched.
    assert!(active_backup.join("app.exe").exists());
    // Locked app's backup was skipped while the app lock was held.
    assert!(locked_backup.join("app.exe").exists());
    // Linked quarantine store never touched outside files.
    assert_eq!(
        std::fs::read(victim_dir.join("keep.txt")).unwrap(),
        b"precious"
    );
    let history = crate::installer::leftovers::history(state.as_ref()).unwrap();
    let live_row = history.iter().find(|r| r.id == "live-prev").unwrap();
    assert_eq!(live_row.status, "needs_review");
    assert!(live_row.backup.is_some());
}

#[tokio::test]
async fn e2e_receiptless_yezi_portable_dir_is_removed_from_its_own_manifest() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());
    let app_id = "e2eowner/legacy";
    let srv = portable_release(
        app_id,
        "1.0.0",
        &[
            ("legacy.exe", synthetic_pe(3, b"legacy").as_slice()),
            ("lib.dll", b"lib"),
        ],
    )
    .await;
    install_portable(&state, &srv, app_id, InstallMode::Install)
        .await
        .unwrap();
    let dir = portable_dir.join("e2eowner-legacy");
    assert!(dir.join("legacy.exe").is_file());
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
    // An installation recorded before file receipts existed.
    state
        .db()
        .unwrap()
        .exec_write(
            "UPDATE installation_instances SET layout='unknown',file_proof=NULL WHERE app_id=?1",
            [app_id],
        )
        .unwrap();
    remove_reviewed(&state, app_id).await;
    assert!(!dir.join("legacy.exe").exists() && !dir.join("lib.dll").exists());
    assert_eq!(std::fs::read(dir.join("notes.txt")).unwrap(), b"mine");

    // Without a YeZi manifest the same receipt-less record stays manual.
    let other = "e2eowner/foreign";
    let foreign = portable_dir.join(crate::installer::portable_dir_name(other));
    std::fs::create_dir_all(&foreign).unwrap();
    let exe = foreign.join("foreign.exe");
    std::fs::write(&exe, synthetic_pe(3, b"foreign")).unwrap();
    seed_installed(
        &state,
        InstalledApp {
            app_id: other.into(),
            app_name: "foreign".into(),
            version: "1".into(),
            version_source: VersionSource::Auto,
            installed_at: 1,
            install_method: "portable_zip".into(),
            install_scope: Some(InstallScope::YeziPortable),
            install_path: exe.to_string_lossy().into_owned(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );
    use crate::installer::leftovers::Outcome;
    if let Ok(Outcome::Confirm { token, .. }) =
        InstallEngine::uninstall_reviewed(&state, other, None, false).await
    {
        assert!(
            InstallEngine::uninstall_reviewed(&state, other, Some(token), false)
                .await
                .is_err()
        );
    }
    assert!(exe.exists());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn e2e_portable_docs_cannot_claim_an_unrelated_system_binary() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, portable) = setup_state(tmp.path());
    let app_id = "e2eowner/bash";
    // The general-purpose resolver can legitimately discover this shell via
    // PATH, but it cannot be a receipt for anything in our portable root.
    let system = yezi_scanner::AppScanner::resolve_executable_path(None, None, "bash").unwrap();
    assert!(!Path::new(&system).starts_with(&portable));
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(
            "bash-1.0.0-win64.zip",
            2_000_000,
            make_zip_bytes(&[("README.md", b"docs")]),
            true,
        )],
    })
    .await;
    let err = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.into(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Install,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("主程序"), "{err}");
    assert!(state
        .db()
        .unwrap()
        .get_installed_app(app_id)
        .unwrap()
        .is_none());
    assert_eq!(registry_state(&state, app_id), Some(DownloadState::Error));
    assert!(!portable
        .join(crate::installer::portable_dir_name(app_id))
        .exists());
}

#[cfg(target_os = "linux")]
fn isolation_appimage(mark: u8) -> Vec<u8> {
    let mut bytes = std::fs::read("/bin/true").unwrap();
    bytes[8..11].copy_from_slice(b"AI\x02");
    bytes.push(mark);
    bytes
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn e2e_appimage_scanner_import_in_plain_and_portable_looking_paths_stays_external() {
    use crate::services::{
        apply_action, preview_file_consent, uninstall_reviewed, LifecycleAction,
    };
    use std::{fs, os::unix::fs::PermissionsExt};
    const ID: &str = "acme/appimagefixture";
    let non_cache_parent = [std::env::current_dir().ok(), std::env::home_dir()]
        .into_iter()
        .flatten()
        .find(|path| !yezi_scanner::AppScanner::is_cache_or_temp_directory(path))
        .expect("scanner fixtures must not resemble transient installers");
    for misleading_path in [false, true] {
        let temp = tempfile::Builder::new()
            .prefix("yezi-appimage-fixture-")
            .tempdir_in(&non_cache_parent)
            .unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (state, _, _) = setup_state(&root);
        let state = Arc::new(state);
        let base = root.join("backup/yezi-apps");
        state
            .db()
            .unwrap()
            .set_setting("portable_dir", base.to_str().unwrap())
            .unwrap();
        let dir = if misleading_path {
            base.join(crate::installer::portable_dir_name(ID))
        } else {
            root.join("ordinary-applications")
        };
        fs::create_dir_all(&dir).unwrap();
        let program = dir.join("AppImageFixture-1.0.0.AppImage");
        let neighbor = dir.join("user-preferences.txt");
        let raw = isolation_appimage(1);
        fs::write(&program, &raw).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o750)).unwrap();
        fs::write(&neighbor, b"user owned").unwrap();

        if misleading_path {
            // Reproduce a legacy, path-inferred record without AppImage proof.
            seed_installed(
                &state,
                InstalledApp {
                    app_id: ID.into(),
                    app_name: "AppImageFixture".into(),
                    version: "1.0.0".into(),
                    version_source: VersionSource::Auto,
                    installed_at: 1,
                    install_method: "portable_zip".into(),
                    install_scope: Some(InstallScope::YeziPortable),
                    install_path: program.to_string_lossy().into_owned(),
                    asset_name: "portable_detected".into(),
                    asset_sha256: "system_verified".into(),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                },
            );
            let error = uninstall_reviewed(&state, ID.into(), None, false)
                .await
                .unwrap_err();
            assert!(error.to_string().contains("重新扫描"), "{error}");
            assert!(state
                .db()
                .unwrap()
                .installation(ID)
                .unwrap()
                .removal_grant
                .is_none());
            assert!(crate::services::unmanage_app(&state, ID.into()).unwrap());
            assert_eq!(fs::read(&program).unwrap(), raw);
        }

        let observations = if misleading_path {
            yezi_scanner::custom_paths::scan_portable_dir(&base)
        } else {
            yezi_scanner::custom_paths::scan_custom_dir(&dir)
        };
        let scanned = observations
            .into_iter()
            .find(|item| item.display_icon.as_deref() == program.to_str())
            .expect("physical scanner must see the AppImage");
        let hint = matches!(
            scanned.source_kind,
            Some(yezi_scanner::SourceKind::PortableDir)
        )
        .then(|| "portable_zip".to_owned());
        assert_eq!(hint.is_some(), misleading_path);
        let imported = crate::services::scanner::import_matched_apps(
            state.clone(),
            vec![crate::scanner::ImportAppRequest {
                expected_link_target: None,
                deb_entry_choice: None,
                app_id: ID.into(),
                app_name: "AppImageFixture".into(),
                version: scanned.display_version,
                install_path: scanned.display_icon,
                uninstall_command: None,
                installed_at: scanned.installed_at,
                install_method: hint,
                package_name: None,
            }],
        )
        .await
        .unwrap();
        assert_eq!(imported, 1);
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_installed_app(ID)
                .unwrap()
                .unwrap()
                .install_scope,
            Some(InstallScope::ExternalInplace),
        );
        let plan = preview_file_consent(&state, ID.into(), LifecycleAction::BindFile)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(Path::new(&plan.target), program);
        apply_action(&state, plan.token).await.unwrap();
        let original_id = state
            .db()
            .unwrap()
            .installation(ID)
            .unwrap()
            .installation_id;
        let mut previous = raw;
        for (tag, marker) in [("2.0.0", 2u8), ("3.0.0", 3)] {
            let bytes = isolation_appimage(marker);
            let srv = start_mock_github(MockReleaseSpec {
                tag_name: tag,
                assets: vec![("AppImageFixture.AppImage", 5_000_000, bytes.clone(), true)],
            })
            .await;
            let row = install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&srv.base),
                    forge: None,
                },
                InstallRequest {
                    app_id: ID.into(),
                    mode: InstallMode::Update,
                    ..Default::default()
                },
                TargetHost::current(),
            )
            .await
            .unwrap();
            assert_eq!(row.version, tag);
            assert_eq!(row.asset_sha256, sha256_hex(&bytes));
            assert_eq!(Path::new(&row.install_path), program);
            assert_eq!(row.install_scope, Some(InstallScope::ExternalInplace));
            let current = state.db().unwrap().installation(ID).unwrap();
            assert_eq!(current.layout, "appimage");
            assert_eq!(current.ownership, "external");
            assert_eq!(current.installation_id, original_id);
            assert!(current.removal_grant.is_none());
            assert_eq!(fs::read(&program).unwrap(), bytes);
            assert_eq!(
                program.metadata().unwrap().permissions().mode() & 0o7777,
                0o750
            );
            assert_eq!(fs::read(&neighbor).unwrap(), b"user owned");
            assert!(crate::installer::leftovers::history(state.as_ref())
                .unwrap()
                .iter()
                .all(|record| record.backup.is_none()));
            assert!(parked_slots(program.parent().unwrap()).is_empty());
            assert_ne!(bytes, previous);
            previous = bytes;
            if marker == 2 {
                // The placeholder is no longer present. A real previous asset
                // prefers the same product and release channel when multiple
                // AppImages exist in a release.
                use crate::installer::download::select_download_asset_with_plan;
                for different in ["AnotherProduct.AppImage", "AppImageFixture-beta.AppImage"] {
                    let ranked = start_mock_github(MockReleaseSpec {
                        tag_name: "2.1.0",
                        assets: vec![
                            (different, 5_000_000, isolation_appimage(4), true),
                            (
                                "AppImageFixture.AppImage",
                                5_000_000,
                                isolation_appimage(5),
                                true,
                            ),
                        ],
                    })
                    .await;
                    let source = SourcesHost {
                        state: state.as_ref(),
                        system_tools: false,
                        sources: DetailSources {
                            github_api_base: Some(&ranked.base),
                            forge: None,
                        },
                    };
                    let layout = InstalledLayout::LinuxAppImage {
                        file_path: program.clone(),
                        is_yezi_managed: false,
                    };
                    let (_, chosen) = select_download_asset_with_plan(
                        &source,
                        ID,
                        InstallMode::Update,
                        &layout,
                        None,
                        TargetHost::current(),
                    )
                    .await
                    .unwrap();
                    assert_eq!(chosen.name, "AppImageFixture.AppImage", "{different}");
                    assert!(ranked
                        .requests()
                        .iter()
                        .all(|line| !line.contains(&format!("/dl/{different}"))));
                    let unchanged = state.db().unwrap().get_installed_app(ID).unwrap().unwrap();
                    assert_eq!(unchanged.version, "2.0.0");
                    assert_eq!(unchanged.asset_name, "AppImageFixture.AppImage");
                    assert_eq!(fs::read(&program).unwrap(), previous);
                    assert_eq!(fs::read(&neighbor).unwrap(), b"user owned");
                }
            }
        }
        drop(state);
        let (reopened, _, _) = setup_state(&root);
        let current = reopened.db().unwrap().installation(ID).unwrap();
        assert_eq!(current.ownership, "external");
        assert_eq!(current.installation_id, original_id);
        assert!(current.removal_grant.is_none());
        let reopened = Arc::new(reopened);
        assert!(uninstall_reviewed(&reopened, ID.into(), None, false)
            .await
            .is_err());
        assert_eq!(fs::read(&program).unwrap(), previous);
        assert_eq!(fs::read(&neighbor).unwrap(), b"user owned");
    }
}

#[cfg(all(
    target_os = "linux",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[tokio::test]
async fn e2e_appimage_payload_arch_failure_preserves_managed_bytes_and_confirmed_removal() {
    use crate::services::{uninstall_reviewed, UninstallOutcome};
    use std::{fs, os::unix::fs::PermissionsExt};
    const ID: &str = "acme/managedimage";
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let state = Arc::new(state);
    let host = TargetHost::current();
    let asset = format!("ManagedImage-{}.AppImage", host.arch.as_str());
    let v1 = isolation_appimage(1);
    let v2 = isolation_appimage(2);
    let mut wrong = v2.clone();
    let alternate = if cfg!(target_arch = "x86_64") {
        183u16
    } else {
        62u16
    };
    wrong[18..20].copy_from_slice(&alternate.to_le_bytes());
    let run = |base, mode| {
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(base),
                forge: None,
            },
            InstallRequest {
                app_id: ID.into(),
                mode,
                asset_name: None,
                ..Default::default()
            },
            host,
        )
    };
    let initial = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(&asset, 5_000_000, v1.clone(), true)],
    })
    .await;
    let row = run(&initial.base, InstallMode::Install).await.unwrap();
    assert_eq!(row.install_scope, Some(InstallScope::YeziPortable));
    assert_eq!(row.asset_sha256, sha256_hex(&v1));
    let path = PathBuf::from(&row.install_path);
    let neighbor = path.parent().unwrap().join("user-settings");
    fs::write(&neighbor, b"keep").unwrap();
    let before = state.db().unwrap().installation(ID).unwrap();
    assert_eq!(before.ownership, "yezi");
    assert_eq!(
        path.metadata().unwrap().permissions().mode() & 0o7777,
        0o755
    );
    use crate::installer::leftovers::{history, HistoryAction};
    let actions = || {
        history(state.as_ref())
            .unwrap()
            .into_iter()
            .map(|r| {
                assert_eq!(r.app_id, ID);
                assert_eq!(r.status, "completed");
                assert!(r.backup.is_none());
                (r.action.unwrap(), r.version.unwrap())
            })
            .collect::<Vec<_>>()
    };
    let initial_history = actions();
    assert_eq!(
        initial_history,
        [(HistoryAction::Install, "1.0.0".to_string())]
    );
    let contradictory = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(&asset, 5_000_000, wrong, true)],
    })
    .await;
    let err = run(&contradictory.base, InstallMode::Update)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("架构"), "{err}");
    assert!(contradictory
        .requests()
        .iter()
        .any(|line| line.contains("/dl/ManagedImage")));
    assert_eq!(fs::read(&path).unwrap(), v1);
    assert_eq!(fs::read(&neighbor).unwrap(), b"keep");
    assert_eq!(state.db().unwrap().installation(ID).unwrap(), before);
    let still_old = state.db().unwrap().get_installed_app(ID).unwrap().unwrap();
    assert_eq!(still_old.version, "1.0.0");
    assert_eq!(still_old.asset_sha256, sha256_hex(&v1));
    assert_eq!(actions(), initial_history);
    let correct = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(&asset, 5_000_000, v2.clone(), true)],
    })
    .await;
    let updated = run(&correct.base, InstallMode::Update).await.unwrap();
    assert_eq!(updated.asset_sha256, sha256_hex(&v2));
    assert_eq!(updated.version, "2.0.0");
    assert_eq!(updated.install_path, row.install_path);
    assert_eq!(fs::read(&path).unwrap(), v2);
    assert_eq!(
        path.metadata().unwrap().permissions().mode() & 0o7777,
        0o755
    );
    assert_eq!(
        state
            .db()
            .unwrap()
            .installation(ID)
            .unwrap()
            .installation_id,
        before.installation_id
    );
    assert_eq!(
        actions(),
        [
            (HistoryAction::Update, "2.0.0".to_string()),
            (HistoryAction::Install, "1.0.0".to_string())
        ]
    );
    assert!(parked_slots(path.parent().unwrap()).is_empty());
    let UninstallOutcome::Confirm { token, .. } =
        uninstall_reviewed(&state, ID.into(), None, false)
            .await
            .unwrap()
    else {
        panic!("managed AppImage still requires separate removal confirmation");
    };
    assert!(path.is_file());
    assert!(matches!(
        uninstall_reviewed(&state, ID.into(), Some(token), false)
            .await
            .unwrap(),
        UninstallOutcome::Done { .. }
    ));
    assert!(!path.exists());
    assert!(state
        .db()
        .unwrap()
        .get_managed_record(ID)
        .unwrap()
        .is_none());
    assert_eq!(fs::read(&neighbor).unwrap(), b"keep");
}

#[tokio::test]
async fn e2e_yezi_portable_dir_install_upgrade_preserves_user_data_and_uninstalls() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let app_id = "e2eowner/e2eportabletool";
    let v1_exe = synthetic_pe(3, b"app-v1");
    let v1_zip = make_zip_bytes(&[("app.exe", &v1_exe), ("old-plugin.dll", b"old-plugin-v1")]);

    let srv_v1 = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![("e2eportabletool-1.0.0-win64.zip", 2_000_000, v1_zip, true)],
    })
    .await;

    let installed_v1 = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv_v1.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.to_string(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Install,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .expect("fresh portable install must succeed");

    let app_dir = portable_dir.join("e2eowner-e2eportabletool");
    assert_eq!(installed_v1.install_scope, Some(InstallScope::YeziPortable));
    assert_eq!(
        Path::new(&installed_v1.install_path),
        app_dir.join("app.exe")
    );
    assert!(app_dir.join("app.exe").is_file());
    assert!(app_dir.join("old-plugin.dll").is_file());
    assert!(app_dir.join(".yezi-manifest.json").is_file());

    // Simulate user data added inside the YeZi-managed directory.
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    std::fs::write(app_dir.join("config.json"), b"{\"port\":8080}").unwrap();
    std::fs::write(app_dir.join("data/state.db"), b"user-db-payload").unwrap();

    // Even a user-created executable with the expected name cannot make a
    // documentation-only archive valid. Do not replace v1, its manifest or data.
    std::fs::write(app_dir.join("e2eportabletool.exe"), b"user-file").unwrap();
    let manifest = std::fs::read(app_dir.join(".yezi-manifest.json")).unwrap();
    let bad = start_mock_github(MockReleaseSpec {
        tag_name: "1.1.0",
        assets: vec![(
            "e2eportabletool-1.1.0-win64.zip",
            2_000_000,
            make_zip_bytes(&[("README.md", b"docs")]),
            true,
        )],
    })
    .await;
    let err = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&bad.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.into(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Update,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("主程序"), "{err}");
    assert_eq!(registry_state(&state, app_id), Some(DownloadState::Error));
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(app_id)
            .unwrap()
            .unwrap()
            .version,
        "1.0.0"
    );
    assert_eq!(
        std::fs::read(app_dir.join(".yezi-manifest.json")).unwrap(),
        manifest
    );
    assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), v1_exe);
    assert_eq!(
        std::fs::read(app_dir.join("data/state.db")).unwrap(),
        b"user-db-payload"
    );
    assert!(!app_dir.join("README.md").exists());

    // Serve v2 release and clear detail cache timestamp? Auto update uses revalidated endpoint.
    let v2_exe = synthetic_pe(3, b"app-v2");
    let v2_zip = make_zip_bytes(&[("app.exe", &v2_exe), ("new-plugin.dll", b"new-plugin-v2")]);
    let srv_v2 = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![("e2eportabletool-2.0.0-win64.zip", 2_000_000, v2_zip, true)],
    })
    .await;

    let damaged_manifest = app_dir.join(".yezi-manifest.json");
    std::fs::write(&damaged_manifest, b"{").unwrap();
    let updated_v2 = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv_v2.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.to_string(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Update,
            ..Default::default()
        },
        win_host(),
    )
    .await;
    if cfg!(target_os = "macos") {
        // A user file needs a verified ACL-preserving migration. Refusing it
        // must leave the previous application and user bytes intact.
        assert!(updated_v2.unwrap_err().to_string().contains("ACL"));
        assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), v1_exe);
        assert_eq!(
            std::fs::read(app_dir.join("data/state.db")).unwrap(),
            b"user-db-payload"
        );
        assert_eq!(
            std::fs::read(app_dir.join(".yezi-manifest.json")).unwrap(),
            b"{"
        );
        return;
    }
    let updated_v2 = updated_v2.expect("portable dir upgrade must succeed");

    assert_eq!(updated_v2.version, "2.0.0");
    assert_eq!(updated_v2.install_scope, Some(InstallScope::YeziPortable));
    assert_eq!(Path::new(&updated_v2.install_path), app_dir.join("app.exe"));
    assert_eq!(
        std::fs::read(app_dir.join("e2eportabletool.exe")).unwrap(),
        b"user-file"
    );
    assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), v2_exe);
    assert!(
        !app_dir.join("old-plugin.dll").exists(),
        "stale v1 managed plugin must be pruned via manifest diff"
    );
    assert_eq!(
        std::fs::read(app_dir.join("new-plugin.dll")).unwrap(),
        b"new-plugin-v2"
    );
    assert_eq!(
        std::fs::read(app_dir.join("config.json")).unwrap(),
        b"{\"port\":8080}"
    );
    assert_eq!(
        std::fs::read(app_dir.join("data/state.db")).unwrap(),
        b"user-db-payload"
    );

    std::fs::write(&damaged_manifest, b"").unwrap();
    use crate::installer::leftovers::Outcome;
    let preview = InstallEngine::uninstall_reviewed(&state, app_id, None, false)
        .await
        .unwrap();
    let Outcome::Confirm { token, .. } = preview else {
        panic!("preview required")
    };
    assert!(app_dir.exists());
    let removed = InstallEngine::uninstall_reviewed(&state, app_id, Some(token), false)
        .await
        .unwrap();
    assert!(matches!(removed, Outcome::Done { .. }));
    assert!(!app_dir.join("app.exe").exists());
    assert!(!app_dir.join("new-plugin.dll").exists());
    assert!(!app_dir.join(".yezi-manifest.json").exists());
    assert_eq!(
        std::fs::read(app_dir.join("config.json")).unwrap(),
        br#"{"port":8080}"#
    );
    assert_eq!(
        std::fs::read(app_dir.join("data/state.db")).unwrap(),
        b"user-db-payload"
    );
    // Removal and the upgrade keep no copies: nothing parked beside the
    // directory, nothing in a private store, no backup left in the history.
    let history = crate::installer::leftovers::history(&state).unwrap();
    assert!(history
        .iter()
        .any(|row| row.status == "removed" && row.backup.is_none()));
    assert!(history.iter().all(|row| row.backup.is_none()));
    // Installing, updating and uninstalling each leave one entry, newest first.
    use crate::services::HistoryAction;
    assert_eq!(
        history
            .iter()
            .map(|row| (
                row.action.unwrap(),
                row.previous_version.as_deref(),
                row.version.as_deref()
            ))
            .collect::<Vec<_>>(),
        [
            (HistoryAction::Uninstall, None, Some("2.0.0")),
            (HistoryAction::Update, Some("1.0.0"), Some("2.0.0")),
            (HistoryAction::Install, None, Some("1.0.0")),
        ]
    );
    assert!(parked_slots(&portable_dir).is_empty());
    assert!(!tmp.path().join("quarantine").exists());
    // Explicit fresh parent is the only safe reinstall when the old directory survives.
    let alternate = tmp.path().join("alternate");
    let reinstalled = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv_v2.base),
            forge: None,
        },
        InstallRequest {
            app_id: app_id.into(),
            asset_name: None,
            custom_install_dir: Some(alternate.to_string_lossy().into_owned()),
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Install,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .unwrap();
    let fresh = state.db().unwrap().installation(app_id).unwrap();
    assert!(history
        .iter()
        .all(|r| r.installation_id.as_ref() != Some(&fresh.installation_id)));
    assert!(Path::new(&reinstalled.install_path).starts_with(&alternate));
    assert_eq!(std::fs::read(reinstalled.install_path).unwrap(), v2_exe);
    assert_eq!(
        std::fs::read(app_dir.join("config.json")).unwrap(),
        br#"{"port":8080}"#
    );
    assert!(!app_dir.join("app.exe").exists());
}

#[tokio::test]
async fn e2e_format_mismatch_external_single_binary_fails_closed() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let shared_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let jbgit_exe = shared_bin.join("jbgit.exe");
    let v1_bytes = synthetic_pe(3, b"jbgit-v1");
    std::fs::write(&jbgit_exe, &v1_bytes).unwrap();

    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-windows-amd64.exe".to_string(),
            asset_sha256: sha256_hex(&v1_bytes),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    let setup_bytes = synthetic_pe(2, b"NullsoftInst");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![("jbgit-setup.exe", 5_000_000, setup_bytes, true)],
    })
    .await;

    let err = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: "acme/jbgit".to_string(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Update,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .expect_err("format mismatch must fail closed");

    let err_msg = err.to_string();
    assert!(
        err_msg.contains("匹配的更新包") && err_msg.contains("setup_exe"),
        "unexpected error: {err_msg}"
    );
    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v1_bytes);
    assert!(!portable_dir.exists());
}

/// 裸 `.exe` 入围后经 PE 嗅探判定为安装器：下载后规划阶段拒绝，注册表快照必须落为 `error`
/// 而不是停留在下载器写下的 `verified`。
#[tokio::test]
async fn e2e_post_download_plan_rejection_records_error_snapshot() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let shared_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let jbgit_exe = shared_bin.join("jbgit.exe");
    let v1_bytes = synthetic_pe(3, b"jbgit-v1");
    std::fs::write(&jbgit_exe, &v1_bytes).unwrap();

    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-windows-amd64.exe".to_string(),
            asset_sha256: sha256_hex(&v1_bytes),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(
            "jbgit-windows-amd64.exe",
            5_000_000,
            synthetic_pe(2, b"NullsoftInst"),
            true,
        )],
    })
    .await;

    let err = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: "acme/jbgit".to_string(),
            mode: InstallMode::Update,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .expect_err("installer disguised as a bare .exe must be rejected after sniffing");

    assert!(!err.is_cancelled());
    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v1_bytes);
    assert!(!portable_dir.exists());
    assert_eq!(
        registry_state(&state, "acme/jbgit"),
        Some(DownloadState::Error),
        "unexpected error: {err}"
    );
}

fn registry_state(state: &AppState, app_id: &str) -> Option<DownloadState> {
    state
        .downloads
        .snapshot()
        .into_iter()
        .find(|t| t.task_id == app_id)
        .map(|t| t.state)
}

#[tokio::test]
async fn system_update_rechecks_console_exe_after_download_before_starting() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable) = setup_state(tmp.path());
    let id = "acme/desktool";
    let old = tmp.path().join("DeskTool.exe");
    let bytes = synthetic_pe(2, b"desktop application");
    std::fs::write(&old, &bytes).unwrap();
    seed_installed(
        &state,
        InstalledApp {
            app_id: id.into(),
            app_name: "DeskTool".into(),
            version: "1.0.0".into(),
            version_source: VersionSource::Auto,
            installed_at: 1,
            install_method: "setup_exe".into(),
            install_scope: Some(InstallScope::SystemInstaller),
            install_path: old.to_string_lossy().into(),
            asset_name: "DeskTool-1.0-Setup.exe".into(),
            asset_sha256: sha256_hex(&bytes),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );
    let asset = "desktool-windows-amd64.exe";
    let server = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(asset, 5_000_000, synthetic_pe(3, b"console utility"), true)],
    })
    .await;
    for explicit in [false, true] {
        let result = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&server.base),
                forge: None,
            },
            InstallRequest {
                app_id: id.into(),
                mode: InstallMode::Update,
                asset_name: explicit.then(|| asset.into()),
                ..Default::default()
            },
            recording_env(win_host(), |_, _, _| panic!("not an installer")),
        )
        .await;
        if explicit {
            // An explicit choice of a standalone build is a separate portable
            // install; the system installation is left untouched.
            let installed = result.unwrap();
            assert_eq!(installed.install_scope, Some(InstallScope::YeziPortable));
            assert!(Path::new(&installed.install_path).starts_with(&portable));
            assert_eq!(std::fs::read(&old).unwrap(), bytes);
            continue;
        }
        let err = result.unwrap_err();
        assert!(!err.is_cancelled());
        assert!(err.to_string().contains("仅下载"), "{err}");
        assert_eq!(std::fs::read(&old).unwrap(), bytes);
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_installed_app(id)
                .unwrap()
                .unwrap()
                .version,
            "1.0.0"
        );
        assert!(!portable.exists());
    }
}

static PACKAGE_HANDOFFS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[tokio::test]
async fn windows_app_packages_reach_the_system_installer_and_stay_pending_until_registered() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![
            (
                "Packaged-2.0.0-x64.msix",
                5_000_000,
                b"not an executable".to_vec(),
                true,
            ),
            (
                "Packaged-2.0.0.msixbundle",
                5_000_000,
                b"another package".to_vec(),
                true,
            ),
        ],
    })
    .await;
    let pending = || {
        state
            .db()
            .unwrap()
            .pending_external_installations()
            .unwrap()
    };
    let mut expected_handoffs = 0;
    for asset in [
        None,
        Some("Packaged-2.0.0-x64.msix"),
        Some("Packaged-2.0.0.msixbundle"),
    ] {
        let result = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "e2eowner/packaged".into(),
                asset_name: asset.map(str::to_owned),
                ..Default::default()
            },
            recording_env(win_host(), |path, kind, _| {
                assert_eq!(kind, &AssetKind::SetupExe);
                assert!(path.extension().is_some_and(
                    |e| e.eq_ignore_ascii_case("msix") || e.eq_ignore_ascii_case("msixbundle")
                ));
                PACKAGE_HANDOFFS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async { Ok(()) })
            }),
        )
        .await;
        // App Installer returns before registration can be observed.
        assert!(
            matches!(result, Err(crate::AppError::InstallNeedsVerification)),
            "{asset:?}: {result:?}"
        );
        expected_handoffs += 1;
        assert_eq!(
            crate::installer::leftovers::history(&state).unwrap().len(),
            expected_handoffs
        );
        assert_eq!(pending().len(), 1);
        assert_eq!(
            PACKAGE_HANDOFFS.load(std::sync::atomic::Ordering::SeqCst),
            expected_handoffs
        );
    }
    assert_eq!(expected_handoffs, 3);
    let id = "e2eowner/packaged";
    let source = SourcesHost {
        state: &state,
        sources: DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        system_tools: false,
    };
    let host = win_host();
    let mut detail = source.resolve_detail(id, false).await.unwrap();
    source.install_environment().project(&mut detail, host);
    let events = EventHub::new(16);
    for (name, bytes) in [
        ("Packaged-2.0.0-x64.msix", b"not an executable".as_slice()),
        ("Packaged-2.0.0.msixbundle", b"another package".as_slice()),
    ] {
        use crate::models::ActionAvailability;
        let actions = detail
            .releases
            .iter()
            .find(|asset| asset.name == name)
            .unwrap()
            .actions
            .unwrap();
        assert_eq!(actions.install, ActionAvailability::RequiresInspection);
        assert_eq!(actions.update, ActionAvailability::RequiresInspection);
        assert_eq!(actions.download, ActionAvailability::Available);
        let downloaded =
            crate::installer::download::download_only(&events, &source, id, Some(name))
                .await
                .unwrap();
        assert!(downloaded.verified);
        assert_eq!(std::fs::read(downloaded.file_path).unwrap(), bytes);
    }
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
    // Explicit import supersedes the handoff without deleting its history.
    let pending_rows = pending();
    let revision = state.db().unwrap().installation_revision(id).unwrap();
    let path = tmp.path().join("packaged.exe");
    std::fs::write(&path, b"another source").unwrap();
    let state = Arc::new(state);
    let request = crate::scanner::ImportAppRequest {
        app_id: id.into(),
        app_name: "Packaged".into(),
        version: "1.0.0".into(),
        install_path: Some(path.display().to_string()),
        installed_at: Some(1),
        uninstall_command: None,
        install_method: None,
        package_name: None,
        expected_link_target: None,
        deb_entry_choice: None,
    };
    crate::services::import_matched_apps(state.clone(), vec![request])
        .await
        .unwrap();
    let db = state.db().unwrap();
    assert!(db.installation_revision(id).unwrap() > revision);
    assert!(db.pending_external_installations().unwrap().is_empty());
    for (key, raw) in pending_rows {
        assert_eq!(
            db.uninstall_detail(&key, "external_install_check").unwrap(),
            Some(raw)
        );
    }
}

static EXTERNAL_INSTALLER_CALLS: std::sync::Mutex<Vec<(PathBuf, AssetKind)>> =
    std::sync::Mutex::new(Vec::new());

fn recording_env(
    host: TargetHost,
    run_external_installer: crate::installer::engine::ExternalInstallerRunner,
) -> EngineEnv {
    EngineEnv {
        run_external_installer,
        ..EngineEnv::from(host)
    }
}

// Persisted by main after an interrupted handoff. In particular it has asset
// metadata but predates located_before and the history action field.
#[tokio::test]
async fn main_pending_setup_survives_reopen_without_blocking_explicit_replacement() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    const ID: &str = "acme/t3lock";
    const KIND: &str = "external_install_check";
    for action in ["retry", "upgrade", "portable", "import"] {
        let tmp = yezi_net::test_support::private_tempdir();
        let mut prior: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/main_pending_setup.json"))
                .unwrap();
        prior["exited"] = (action != "retry").into();
        let key = prior["id"].as_str().unwrap().to_owned();
        {
            let db = Database::open(tmp.path().join("lifecycle.db")).unwrap();
            db.save_uninstall_history(&key, KIND, &prior.to_string())
                .unwrap();
        }
        let (state, _, _) = setup_state(tmp.path());
        let state = Arc::new(state);
        assert_eq!(
            state
                .db()
                .unwrap()
                .pending_external_installations()
                .unwrap()
                .len(),
            1
        );
        match action {
            "import" => {
                let path = tmp.path().join("t3lock.exe");
                std::fs::write(&path, synthetic_pe(3, b"import")).unwrap();
                let request = serde_json::from_value(serde_json::json!({
                    "app_id": ID, "app_name":"T3 Lock", "version":"2.0.0",
                    "install_path": path, "installed_at":1
                }))
                .unwrap();
                crate::services::import_matched_apps(state.clone(), vec![request])
                    .await
                    .unwrap();
                let imported = state.db().unwrap().get_installed_app(ID).unwrap().unwrap();
                assert_eq!(Path::new(&imported.install_path), path);
            }
            "portable" => {
                let exe = synthetic_pe(3, b"portable");
                let srv = portable_release(ID, "2.0.0", &[("t3lock.exe", &exe)]).await;
                let app = install_portable(&state, &srv, ID, InstallMode::Install)
                    .await
                    .unwrap();
                assert_eq!(std::fs::read(app.install_path).unwrap(), exe);
            }
            _ => {
                let (tag, asset) = if action == "retry" {
                    ("v0.1.17", "T3-Lock-0.1.17-x64.exe")
                } else {
                    ("v2.0.0", "T3-Lock-2.0.0-x64.exe")
                };
                let srv = start_mock_github(MockReleaseSpec {
                    tag_name: tag,
                    assets: vec![(asset, 5_000_000, synthetic_pe(2, b"NullsoftInst"), true)],
                })
                .await;
                let before = RUNS.load(Ordering::SeqCst);
                let mut env = recording_env(win_host(), |_, _, _| {
                    RUNS.fetch_add(1, Ordering::SeqCst);
                    Box::pin(async { Ok(()) })
                });
                env.external_evidence.located = |_, _| Some(vec![]);
                env.external_evidence.installer = |_, _| None;
                let result = install_or_update_with_sources(
                    None,
                    &state,
                    DetailSources {
                        github_api_base: Some(&srv.base),
                        forge: None,
                    },
                    InstallRequest {
                        app_id: ID.into(),
                        ..Default::default()
                    },
                    env,
                )
                .await;
                assert!(
                    matches!(result, Err(crate::AppError::InstallNeedsVerification)),
                    "{result:?}"
                );
                assert_eq!(RUNS.load(Ordering::SeqCst), before + 1);
                let db = state.db().unwrap();
                let pending = db.pending_external_installations().unwrap();
                assert_eq!(pending.len(), 1);
                assert_eq!(pending[0].0, key);
                let active: serde_json::Value = serde_json::from_str(&pending[0].1).unwrap();
                assert_eq!(active["asset"]["name"], asset);
                assert_eq!(active["exited"], true);
                if action == "retry" {
                    assert_eq!(active["asset_sha256"], prior["asset_sha256"]);
                }
                drop(db);
                let history = crate::installer::leftovers::history(state.as_ref()).unwrap();
                let db = state.db().unwrap();
                assert_eq!(history.len(), 2);
                let archived = history.into_iter().find(|row| row.id != key).unwrap();
                prior["id"] = archived.id.clone().into();
                let saved = db.uninstall_detail(&archived.id, KIND).unwrap().unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&saved).unwrap(),
                    prior
                );
                continue;
            }
        }
        let db = state.db().unwrap();
        assert!(db.pending_external_installations().unwrap().is_empty());
        assert_eq!(
            db.uninstall_detail(&key, KIND).unwrap(),
            Some(prior.to_string())
        );
    }
}

#[tokio::test]
async fn e2e_successful_external_exit_without_an_installed_program_is_not_a_receipt() {
    assert_no_external_receipt("e2eowner/e2enoopsetup", "E2eNoopSetup-1.0.0-Setup.exe").await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn e2e_deb_verified_handoff_and_unowned_update_preserve_state() {
    use std::process::Command;

    if ["/usr/bin/dpkg-deb", "/usr/bin/dpkg", "/usr/bin/dpkg-query"]
        .iter()
        .any(|tool| !Path::new(tool).is_file())
    {
        eprintln!("Skipping deb test: Debian tools unavailable");
        return;
    }
    let sandbox = crate::installer::DebSandbox::new().unwrap();
    let tmp = yezi_net::test_support::private_tempdir();
    let dir = tmp.path().join("fixture");
    std::fs::create_dir_all(dir.join("DEBIAN")).unwrap();
    std::fs::write(
        dir.join("DEBIAN/control"),
        "Package: yezi-fixture-ide\nVersion: 2.0.0\nArchitecture: all\nPriority: optional\nMaintainer: Test <test@example.invalid>\nDescription: Test package\n",
    ).unwrap();
    let deb = tmp.path().join("fixture.deb");
    assert!(Command::new("/usr/bin/dpkg-deb")
        .arg("--build")
        .arg(dir)
        .arg(&deb)
        .status()
        .unwrap()
        .success());
    let id = "acme/fixture";
    let asset = "yezi-fixture-ide_2.0.0_all.deb";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(asset, 5_000_000, std::fs::read(deb).unwrap(), true)],
    })
    .await;
    let (state, _, _) = setup_state(tmp.path());
    let env = recording_env(
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        |path, kind, _| {
            assert_eq!(kind, &AssetKind::Deb);
            let output = Command::new("/usr/bin/dpkg-deb")
                .arg("-f")
                .arg(path)
                .arg("Package")
                .output()
                .unwrap();
            assert_eq!(output.stdout, b"yezi-fixture-ide\n");
            assert!(std::fs::write(path, b"changed").is_err());
            Box::pin(async { Err("simulated dpkg failure".into()) })
        },
    );
    for mode in [InstallMode::Install, InstallMode::Update] {
        if mode == InstallMode::Update {
            let installed = sandbox.root_path().join("fixture-ide");
            std::fs::write(&installed, b"previous version").unwrap();
            seed_installed(
                &state,
                InstalledApp {
                    app_id: id.into(),
                    app_name: "Fixture".into(),
                    version: "1.0.0".into(),
                    version_source: VersionSource::Auto,
                    installed_at: 1_700_000_000,
                    install_method: "deb".into(),
                    install_scope: Some(InstallScope::SystemInstaller),
                    install_path: installed.to_string_lossy().into_owned(),
                    asset_name: "yezi-fixture-ide_1.0.0_all.deb".into(),
                    asset_sha256: "0".repeat(64),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                },
            );
        }
        let err = sandbox
            .scope(install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&srv.base),
                    forge: None,
                },
                InstallRequest {
                    app_id: id.into(),
                    mode,
                    asset_name: (mode == InstallMode::Install).then(|| asset.into()),
                    ..Default::default()
                },
                env,
            ))
            .await
            .unwrap_err();
        let reason = if mode == InstallMode::Install {
            "simulated dpkg failure"
        } else {
            "所属的 deb 软件包"
        };
        assert!(err.to_string().contains(reason), "{mode:?}: {err}");
        assert_eq!(registry_state(&state, id), Some(DownloadState::Error));
        let recorded = state.db().unwrap().get_installed_app(id).unwrap();
        assert_eq!(
            recorded.map(|app| app.version),
            (mode == InstallMode::Update).then(|| "1.0.0".into())
        );
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn e2e_external_exit_cannot_claim_an_unchanged_path_collision() {
    let id = "e2eowner/bash";
    let system =
        yezi_scanner::AppScanner::resolve_installed_app_path("bash", id, Some("bash")).unwrap();
    assert!(Path::new(&system).is_file());
    assert_no_external_receipt(id, "bash-1.0.0-Setup.exe").await;
}

async fn assert_no_external_receipt(id: &str, asset: &str) {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(asset, 5_000_000, synthetic_pe(2, b"NullsoftInst"), true)],
    })
    .await;
    let env = recording_env(win_host(), |_, _, _| Box::pin(async { Ok(()) }));
    let result = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: id.to_string(),
            ..Default::default()
        },
        env,
    )
    .await;
    assert!(
        matches!(result, Err(crate::AppError::InstallNeedsVerification)),
        "{result:?}"
    );
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
    assert_eq!(
        registry_state(&state, id),
        Some(DownloadState::InstallNeedsVerification)
    );
}

static LOOSE_ENTRY: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
static LOOSE_TARGET: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
static LOOSE_LAUNCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// A Setup EXE without ProductName/CompanyName and a registry DisplayName that
// carries the version still records an install after a successful exit. A
// pending or cancelled attempt never locks the next one.
#[tokio::test]
async fn setup_exe_without_version_info_records_a_located_install_and_retries_freely() {
    use crate::installer::engine::ExternalEvidenceReader;
    use std::sync::atomic::Ordering;
    let id = "acme/t3code";
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "v0.1.17",
        assets: vec![(
            "T3-Code-0.1.17-x64.exe",
            5_000_000,
            synthetic_pe(2, b"NullsoftInst"),
            true,
        )],
    })
    .await;
    let installed = tmp
        .path()
        .join("Programs")
        .join("T3 Code")
        .join("T3 Code.exe");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    *LOOSE_ENTRY.lock().unwrap() = None;
    *LOOSE_TARGET.lock().unwrap() = Some(installed.clone());
    LOOSE_LAUNCHES.store(0, Ordering::SeqCst);
    let run = |runner: crate::installer::engine::ExternalInstallerRunner| {
        let mut env = recording_env(win_host(), runner);
        env.external_evidence = ExternalEvidenceReader {
            #[cfg(target_os = "linux")]
            rpm_inventory: |_| None,
            installer: |_, _| None,
            candidates: |_| None,
            program: |_| None,
            located: |name, repo| {
                assert_eq!((name, repo), ("t3code", "acme/t3code"));
                Some(LOOSE_ENTRY.lock().unwrap().iter().cloned().collect())
            },
            version: |_| None,
        };
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: id.into(),
                ..Default::default()
            },
            env,
        )
    };
    // Cancel and failure each leave an activity, but no installation.
    let cancelled = run(|_, _, _| {
        LOOSE_LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(crate::AppError::cancelled("已取消安装")) })
    })
    .await;
    assert!(cancelled.unwrap_err().is_cancelled());
    let failed = run(|_, _, _| {
        LOOSE_LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(crate::AppError::new("installer failed")) })
    })
    .await;
    assert!(failed.is_err());
    let statuses = || {
        let rows = crate::installer::leftovers::history(&state).unwrap();
        let ids: std::collections::HashSet<_> = rows.iter().map(|row| &row.id).collect();
        assert_eq!(ids.len(), rows.len());
        assert!(rows
            .iter()
            .all(|row| row.app_id == id && row.version.as_deref() == Some("v0.1.17")));
        rows.into_iter().map(|row| row.status).collect::<Vec<_>>()
    };
    assert_eq!(statuses(), ["failed", "cancelled"]);
    // An unrelated, similarly named program was already present before launch.
    let other = tmp.path().join("T3 Code Helper.exe");
    std::fs::write(&other, synthetic_pe(2, b"helper")).unwrap();
    *LOOSE_ENTRY.lock().unwrap() = Some(other);
    let pending = run(|_, _, _| {
        LOOSE_LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    })
    .await;
    assert!(
        matches!(pending, Err(crate::AppError::InstallNeedsVerification)),
        "{pending:?}"
    );
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
    assert_eq!(
        statuses(),
        ["install_needs_verification", "failed", "cancelled"]
    );
    assert_eq!(
        state
            .db()
            .unwrap()
            .pending_external_installations()
            .unwrap()
            .len(),
        1
    );
    // The retry launches the installer again and records the located entry.
    let done = run(|_, _, _| {
        LOOSE_LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            let path = LOOSE_TARGET.lock().unwrap().clone().unwrap();
            std::fs::write(&path, synthetic_pe(2, b"t3 code")).unwrap();
            *LOOSE_ENTRY.lock().unwrap() = Some(path);
            Ok(())
        })
    })
    .await
    .unwrap();
    assert_eq!(LOOSE_LAUNCHES.load(Ordering::SeqCst), 4);
    assert_eq!(
        statuses(),
        [
            "completed",
            "install_needs_verification",
            "failed",
            "cancelled"
        ]
    );
    assert!(state
        .db()
        .unwrap()
        .pending_external_installations()
        .unwrap()
        .is_empty());
    assert_eq!(
        Path::new(&done.install_path),
        yezi_model::path_utils::strip_verbatim_drive(installed.canonicalize().unwrap())
    );
    assert_eq!(done.version, "v0.1.17");
    assert_eq!(done.install_scope, Some(InstallScope::SystemInstaller));
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(id)
            .unwrap()
            .unwrap()
            .version,
        "v0.1.17"
    );
}

/// 外部安装器（SetupExe）更新：安装器原地升级既有系统安装，记录保留原 `install_path` 与卸载命令，
/// 且不在 YeZi 便携目录落盘任何副本。
#[tokio::test]
async fn e2e_external_installer_update_must_change_the_recorded_program() {
    external_installer_update_case(None, false).await;
    for marker in [
        b"updated-tool".as_slice(),
        b"same-version-other-product",
        b"unversioned",
        b"unidentified",
        b"low-version",
    ] {
        external_installer_update_case(Some(marker), false).await;
    }
    external_installer_update_case(None, true).await;
}
static EXTERNAL_UPDATE_FIXTURE: std::sync::Mutex<Option<(PathBuf, &'static [u8])>> =
    std::sync::Mutex::new(None);

fn product_evidence(path: &Path) -> Option<crate::installer::engine::ProgramEvidence> {
    use crate::installer::engine::{ProductIdentity, ProgramEvidence};
    let actual = std::fs::read(path).ok()?;
    let cases = [
        (b"exttool-v1".as_slice(), "e2e", Some("1.0.0")),
        (b"updated-tool".as_slice(), "e2e", Some("2.0.0")),
        (
            b"same-version-other-product".as_slice(),
            "different",
            Some("2.0.0"),
        ),
        (b"unversioned".as_slice(), "e2e", None),
        (b"low-version".as_slice(), "e2e", Some("1.5.0")),
    ];
    let (_, product, version) = cases
        .into_iter()
        .find(|(marker, _, _)| actual == synthetic_pe(2, marker))?;
    Some(ProgramEvidence {
        msi_registration: None,
        rpm_instance: None,
        native_stamp: None,
        identity: ProductIdentity {
            product: product.into(),
            publisher: "fixture".into(),
            component: "main".into(),
        },
        version: version.map(str::to_owned),
    })
}

async fn external_installer_update_case(marker: Option<&'static [u8]>, reboot: bool) {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, portable_dir) = setup_state(tmp.path());

    let program_dir = tmp.path().join("Programs").join("E2eExtTool");
    std::fs::create_dir_all(&program_dir).unwrap();
    let main_exe = program_dir.join("E2eExtTool.exe");
    let uninstaller = program_dir.join("Uninstall E2eExtTool.exe");
    std::fs::write(&main_exe, synthetic_pe(2, b"exttool-v1")).unwrap();
    std::fs::write(&uninstaller, synthetic_pe(2, b"uninstaller")).unwrap();
    let uninstall_cmd = format!("\"{}\"", uninstaller.display());

    seed_installed(
        &state,
        InstalledApp {
            app_id: "e2eowner/e2eexttool".to_string(),
            app_name: "E2eExtTool".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "setup_exe".to_string(),
            install_scope: Some(InstallScope::SystemInstaller),
            install_path: main_exe.to_string_lossy().into_owned(),
            asset_name: "E2eExtTool-1.0.0-Setup.exe".to_string(),
            asset_sha256: "0".repeat(64),
            uninstall_command: Some(uninstall_cmd.clone()),
            icon: None,
            icon_bg: None,
        },
    );

    state
        .db()
        .unwrap()
        .save_update_check(&yezi_db::update_results::UpdateCheckRow {
            item: yezi_model::models::UpdateItem {
                release_target: None,
                app_id: "e2eowner/e2eexttool".into(),
                app_name: "E2eExtTool".into(),
                current_version: "1.0.0".into(),
                latest_version: "2.0.0".into(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 1_700_000_000,
        })
        .unwrap();

    let retired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let srv = start_mock_github_retirable(
        MockReleaseSpec {
            tag_name: "2.0.0",
            assets: vec![(
                "E2eExtTool-2.0.0-Setup.exe",
                5_000_000,
                synthetic_pe(2, b"NullsoftInst"),
                true,
            )],
        },
        None,
        false,
        Some(retired.clone()),
    )
    .await;

    EXTERNAL_INSTALLER_CALLS.lock().unwrap().clear();
    *EXTERNAL_UPDATE_FIXTURE.lock().unwrap() = marker.map(|data| (main_exe.clone(), data));
    let mut env = recording_env(win_host(), |path, kind, _app_id| {
        // Isolated downloads are retired after the runner returns. Check the
        // actual input while the installer owns it, not a stale cache path.
        assert!(
            path.is_file(),
            "installer must be the downloaded file: {path:?}"
        );
        assert_eq!(
            std::fs::read(path).unwrap(),
            synthetic_pe(2, b"NullsoftInst")
        );
        EXTERNAL_INSTALLER_CALLS
            .lock()
            .unwrap()
            .push((path.to_path_buf(), kind.clone()));
        if let Some((entry, data)) = EXTERNAL_UPDATE_FIXTURE.lock().unwrap().take() {
            std::fs::write(entry, synthetic_pe(2, data)).unwrap();
        }
        Box::pin(async { Ok(()) })
    });

    env.external_evidence.program = product_evidence;
    if reboot {
        env.run_external_installer = |path, kind, _| {
            EXTERNAL_INSTALLER_CALLS
                .lock()
                .unwrap()
                .push((path.to_owned(), kind.clone()));
            Box::pin(async { Err(crate::AppError::RestartRequired(3010)) })
        };
    }
    let updated = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: "e2eowner/e2eexttool".to_string(),
            mode: InstallMode::Update,
            ..Default::default()
        },
        env,
    )
    .await;

    let calls = EXTERNAL_INSTALLER_CALLS.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "external installer must run exactly once");
    assert_eq!(calls[0].1, AssetKind::SetupExe);
    assert!(!calls[0].0.exists(), "must retire isolated staging files");

    if reboot {
        assert!(matches!(
            updated,
            Err(crate::AppError::RestartRequired(3010))
        ));
        assert_eq!(
            registry_state(&state, "e2eowner/e2eexttool"),
            Some(DownloadState::RestartRequired)
        );
        drop(state);
        let (reopened, _, _) = setup_state(tmp.path());
        let history = crate::installer::leftovers::history(&reopened).unwrap();
        let row = history
            .iter()
            .find(|r| r.app_id == "e2eowner/e2eexttool")
            .unwrap();
        assert_eq!(row.status, "restart_required");
        let pending = reopened
            .db()
            .unwrap()
            .pending_external_installations()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&pending[0].1).unwrap()["action"],
            "update"
        );
        assert!(!row.can_restore && !row.can_rescan && !row.can_delete);
        let recheck = install_or_update_with_sources(
            None,
            &reopened,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "e2eowner/e2eexttool".into(),
                mode: InstallMode::Update,
                ..Default::default()
            },
            recording_env(win_host(), |_, _, _| {
                panic!("a reboot recheck must never invoke the installer")
            }),
        )
        .await;
        assert!(
            matches!(recheck, Err(crate::AppError::RestartRequired(3010))),
            "{recheck:?}"
        );
        assert_eq!(
            reopened
                .db()
                .unwrap()
                .get_installed_app("e2eowner/e2eexttool")
                .unwrap()
                .unwrap()
                .version,
            "1.0.0"
        );
        // A different product at the exact old location and target version is not proof.
        let mut observe = recording_env(win_host(), |_, _, _| {
            panic!("reconciliation must never invoke the installer")
        });
        observe.external_evidence.program = product_evidence;
        std::fs::write(&main_exe, synthetic_pe(2, b"same-version-other-product")).unwrap();
        retired.store(true, std::sync::atomic::Ordering::SeqCst);
        let hits = srv.hits();
        let instance = reopened
            .db()
            .unwrap()
            .installation("e2eowner/e2eexttool")
            .unwrap()
            .installation_id;
        let recheck = || {
            crate::services::installer_query::get_installed_apps_with_external_evidence(
                &reopened,
                observe.external_evidence,
            )
        };
        assert!(recheck()
            .await
            .unwrap()
            .iter()
            .all(|app| app.app_id != "e2eowner/e2eexttool" || app.version == "1.0.0"));
        assert_eq!(
            reopened
                .db()
                .unwrap()
                .get_installed_app("e2eowner/e2eexttool")
                .unwrap()
                .unwrap()
                .version,
            "1.0.0"
        );
        // Only the native resource reader is substituted. Independent product
        // evidence, changed installed bytes and the target version must agree.
        std::fs::write(&main_exe, synthetic_pe(2, b"updated-tool")).unwrap();
        // Interrupt the history write. The next inventory pass must still see
        // a pending receipt and the original version, never a partial success.
        reopened.db().unwrap().exec_write(
            "CREATE TEMP TRIGGER interrupt_history BEFORE UPDATE OF detail ON uninstall_history
             WHEN NEW.kind='external_install_check' AND json_extract(NEW.detail,'$.previous_version')='1.0.0'
             BEGIN SELECT RAISE(ABORT,'history interrupted'); END",
            [],
        ).unwrap();
        recheck().await.unwrap();
        {
            let db = reopened.db().unwrap();
            assert_eq!(db.pending_external_installations().unwrap().len(), 1);
            assert_eq!(
                db.get_managed_record("e2eowner/e2eexttool")
                    .unwrap()
                    .unwrap()
                    .version,
                "1.0.0"
            );
            db.exec_write("DROP TRIGGER interrupt_history", []).unwrap();
        }
        let confirmed = recheck()
            .await
            .unwrap()
            .into_iter()
            .find(|app| app.app_id == "e2eowner/e2eexttool")
            .expect("changed original program plus the exact observed target version");
        assert_eq!(srv.hits(), hits, "bound recheck stays offline");
        assert_eq!(
            reopened
                .db()
                .unwrap()
                .installation("e2eowner/e2eexttool")
                .unwrap()
                .installation_id,
            instance
        );
        assert_eq!(confirmed.version, "2.0.0");
        assert_eq!(Path::new(&confirmed.install_path), main_exe);
        let db = reopened.db().unwrap();
        assert_eq!(
            db.get_installed_app("e2eowner/e2eexttool")
                .unwrap()
                .unwrap()
                .version,
            "2.0.0"
        );
        assert!(db
            .get_cached_update_version("e2eowner/e2eexttool")
            .unwrap()
            .is_none());
        drop(db);
        let rows = crate::installer::leftovers::history(&reopened).unwrap();
        assert_updated_once(&rows, Some("1.0.0"));
        assert_eq!(Path::new(&rows[0].target), main_exe);
        return;
    }
    if !matches!(marker, Some(b"updated-tool" | b"unversioned")) {
        // The installer exited successfully and the original entry is still
        // there: the update is recorded with the observed file version, or the
        // release tag when the program carries no readable version.
        let updated = updated.unwrap_or_else(|e| panic!("{marker:?}: {e}"));
        assert_eq!(PathBuf::from(&updated.install_path), main_exe);
        assert_eq!(updated.asset_name, "E2eExtTool-2.0.0-Setup.exe");
        let observed = match marker {
            None => "1.0.0",
            Some(b"low-version") => "1.5.0",
            _ => "2.0.0",
        };
        assert_eq!(updated.version, observed, "{marker:?}");
        assert!(!portable_dir.exists());
        return;
    }
    let updated = updated.expect("changed program at the bound location");
    assert_eq!(PathBuf::from(&updated.install_path), main_exe);
    assert_eq!(updated.install_scope, Some(InstallScope::SystemInstaller));
    assert_eq!(
        updated.uninstall_command.as_deref(),
        Some(uninstall_cmd.as_str())
    );
    let expected_version = if marker == Some(b"unversioned") {
        "1.0.0"
    } else {
        "2.0.0"
    };
    assert_eq!(updated.version, expected_version);
    assert!(!portable_dir.exists());

    let persisted = state
        .db()
        .unwrap()
        .get_installed_app("e2eowner/e2eexttool")
        .unwrap()
        .expect("db row persisted");
    assert_eq!(persisted.install_path, updated.install_path);
    assert_eq!(persisted.version, expected_version);
    assert!(state
        .db()
        .unwrap()
        .get_cached_update_version("e2eowner/e2eexttool")
        .unwrap()
        .is_none());
    assert_eq!(
        registry_state(&state, "e2eowner/e2eexttool"),
        Some(DownloadState::Verified)
    );
    let rows = crate::installer::leftovers::history(&state).unwrap();
    assert_updated_once(&rows, (expected_version != "1.0.0").then_some("1.0.0"));
}

/// The pending receipt of an external installer becomes the update's only entry.
fn assert_updated_once(rows: &[crate::services::UninstallHistory], previous: Option<&str>) {
    let rows: Vec<_> = rows
        .iter()
        .filter(|row| row.app_id == "e2eowner/e2eexttool")
        .collect();
    let [row] = rows.as_slice() else {
        panic!("{rows:?}")
    };
    assert_eq!(row.status, "completed");
    assert_eq!(row.action, Some(crate::services::HistoryAction::Update));
    assert_eq!(row.previous_version.as_deref(), previous);
}

static FRESH_EXTERNAL_PATHS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
static FRESH_EXTERNAL_LAUNCHES: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[tokio::test]
async fn external_fresh_receipt_survives_restart_and_refuses_ambiguous_products() {
    use crate::installer::engine::{ExpectedProduct, ExternalEvidenceReader};
    use std::sync::atomic::Ordering;

    let id = "e2eowner/freshtool";
    let tmp = yezi_net::test_support::private_tempdir();
    let existing = tmp.path().join("old-freshtool.exe");
    let new = tmp.path().join("new-freshtool.exe");
    let other = tmp.path().join("another-freshtool.exe");
    let wrong = tmp.path().join("different-product.exe");
    std::fs::write(&existing, synthetic_pe(2, b"updated-tool")).unwrap();
    let request = || InstallRequest {
        app_id: id.to_owned(),
        ..Default::default()
    };
    let evidence = ExternalEvidenceReader {
        #[cfg(target_os = "linux")]
        rpm_inventory: |_| None,
        installer: |_, _| {
            Some(ExpectedProduct {
                native_stamp: None,
                product: "e2e".into(),
                publisher: "fixture".into(),
                msi_related: Vec::new(),
                msi_code: None,
            })
        },
        candidates: |_| Some(FRESH_EXTERNAL_PATHS.lock().unwrap().clone()),
        program: product_evidence,
        located: |_, _| None,
        version: |_| None,
    };
    for restart in [true, false] {
        let retired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let srv = start_mock_github_retirable(
            MockReleaseSpec {
                tag_name: "2.0.0",
                assets: vec![(
                    "FreshTool-2.0.0-Setup.exe",
                    5_000_000,
                    synthetic_pe(2, b"NullsoftInst"),
                    true,
                )],
            },
            None,
            false,
            Some(retired.clone()),
        )
        .await;
        let sources = || DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        };
        let fixture = yezi_net::test_support::private_tempdir();
        *FRESH_EXTERNAL_PATHS.lock().unwrap() = vec![existing.clone()];
        FRESH_EXTERNAL_LAUNCHES.store(0, Ordering::SeqCst);
        let (state, _, _) = setup_state(fixture.path());
        let mut env = recording_env(win_host(), |_, _, _| {
            FRESH_EXTERNAL_LAUNCHES.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(crate::AppError::RestartRequired(3010)) })
        });
        if !restart {
            env.run_external_installer = |_, _, _| {
                FRESH_EXTERNAL_LAUNCHES.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(crate::AppError::InstallNeedsVerification) })
            };
        }
        env.external_evidence = evidence;
        let pending = |answer: crate::AppResult<InstalledApp>| {
            if restart {
                assert!(
                    matches!(answer, Err(crate::AppError::RestartRequired(3010))),
                    "{answer:?}"
                );
            } else {
                assert!(
                    matches!(answer, Err(crate::AppError::InstallNeedsVerification)),
                    "{answer:?}"
                );
            }
        };
        pending(install_or_update_with_sources(None, &state, sources(), request(), env).await);
        drop(state);
        retired.store(true, Ordering::SeqCst);
        let gone = reqwest::get(format!(
            "{}/repos/e2eowner/freshtool/releases/latest",
            srv.base
        ))
        .await
        .unwrap();
        assert_eq!(gone.status(), reqwest::StatusCode::GONE);
        let hits = srv.hits();
        let (reopened, _, _) = setup_state(fixture.path());
        let recheck = || {
            crate::services::installer_query::get_installed_apps_with_external_evidence(
                &reopened, evidence,
            )
        };
        reopened
            .db()
            .unwrap()
            .save_uninstall_history("broken", "external_install_check", "{")
            .unwrap();
        // Same released version at a new path, but from a different product.
        std::fs::write(&wrong, synthetic_pe(2, b"same-version-other-product")).unwrap();
        FRESH_EXTERNAL_PATHS.lock().unwrap().push(wrong.clone());
        assert!(recheck()
            .await
            .unwrap()
            .iter()
            .all(|item| item.app_id != id));

        // Independent discovery is ambiguous until exactly one new, proven candidate remains.
        std::fs::write(&other, synthetic_pe(2, b"updated-tool")).unwrap();
        std::fs::write(&new, synthetic_pe(2, b"updated-tool")).unwrap();
        FRESH_EXTERNAL_PATHS
            .lock()
            .unwrap()
            .extend([new.clone(), other.clone()]);
        assert!(recheck()
            .await
            .unwrap()
            .iter()
            .all(|item| item.app_id != id));
        assert!(reopened
            .db()
            .unwrap()
            .get_installed_app(id)
            .unwrap()
            .is_none());

        FRESH_EXTERNAL_PATHS.lock().unwrap().retain(|p| p != &other);
        let result = recheck()
            .await
            .unwrap()
            .into_iter()
            .find(|item| item.app_id == id)
            .expect("unique correct system product should settle locally");
        assert_eq!(result.version, "2.0.0");
        assert_eq!(
            Path::new(&result.install_path),
            yezi_model::path_utils::strip_verbatim_drive(new.canonicalize().unwrap())
        );
        assert_eq!(result.asset_name, "FreshTool-2.0.0-Setup.exe");
        assert_eq!(
            result.asset_sha256,
            sha256_hex(&synthetic_pe(2, b"NullsoftInst"))
        );
        assert_eq!(result.uninstall_command, None);
        assert_eq!(
            srv.hits(),
            hits,
            "offline recheck must not request a release or installer asset"
        );
        let rows = crate::installer::leftovers::history(&reopened).unwrap();
        let own: Vec<_> = rows.iter().filter(|row| row.app_id == id).collect();
        let [row] = own.as_slice() else {
            panic!("{own:?}")
        };
        assert_eq!(row.status, "completed");
        assert_eq!(row.action, Some(crate::services::HistoryAction::Install));
        assert_eq!(row.target, result.install_path);
        // A second read is a no-op, not another installation generation.
        let rev = reopened.db().unwrap().installation_revision(id).unwrap();
        assert!(recheck()
            .await
            .unwrap()
            .iter()
            .any(|item| item.app_id == id));
        assert_eq!(
            reopened.db().unwrap().installation_revision(id).unwrap(),
            rev
        );
        assert_eq!(FRESH_EXTERNAL_LAUNCHES.load(Ordering::SeqCst), 1);
    }
}

/// 外部安装向导被用户关闭：错误以 [`crate::AppError::Cancelled`] 结构化返回，记录保持不变，
/// 注册表快照终态为 `cancelled`。
#[tokio::test]
async fn e2e_external_installer_cancellation_is_typed_and_keeps_record() {
    let tmp = yezi_net::test_support::private_tempdir();
    static STARTED: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(0);
    static FINISH: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(0);
    static STAGED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    let (state, dl, _portable_dir) = setup_state(tmp.path());

    let program_dir = tmp.path().join("Programs").join("E2eCancelTool");
    std::fs::create_dir_all(&program_dir).unwrap();
    let main_exe = program_dir.join("E2eCancelTool.exe");
    std::fs::write(&main_exe, synthetic_pe(2, b"canceltool-v1")).unwrap();
    let original = InstalledApp {
        app_id: "e2eowner/e2ecanceltool".to_string(),
        app_name: "E2eCancelTool".to_string(),
        version: "1.0.0".to_string(),
        version_source: VersionSource::Manual,
        installed_at: 1_700_000_000,
        install_method: "setup_exe".to_string(),
        install_scope: Some(InstallScope::SystemInstaller),
        install_path: main_exe.to_string_lossy().into_owned(),
        asset_name: "E2eCancelTool-1.0.0-Setup.exe".to_string(),
        asset_sha256: "0".repeat(64),
        uninstall_command: Some("\"C:\\nonexistent\\uninstall.exe\"".to_string()),
        icon: None,
        icon_bg: None,
    };
    seed_installed(&state, original.clone());

    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(
            "E2eCancelTool-2.0.0-Setup.exe",
            5_000_000,
            synthetic_pe(2, b"NullsoftInst"),
            true,
        )],
    })
    .await;

    let env = recording_env(win_host(), |path, _kind, _app_id| {
        *STAGED.lock().unwrap() = Some(path.to_owned());
        STARTED.add_permits(1);
        Box::pin(async {
            FINISH.acquire().await.unwrap().forget();
            Err(crate::AppError::cancelled(
                "用户取消了安装向导或安装已中止 (退出代码: 1602)",
            ))
        })
    });

    let attempt = Some(9901);
    let id = "e2eowner/e2ecanceltool";
    let job = crate::installer::with_download_attempt(
        attempt,
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "e2eowner/e2ecanceltool".to_string(),
                mode: InstallMode::Update,
                ..Default::default()
            },
            env,
        ),
    );
    let boundary = async {
        STARTED.acquire().await.unwrap().forget();
        assert_eq!(registry_state(&state, id), Some(DownloadState::Installing));
        let path = STAGED.lock().unwrap().clone().unwrap();
        assert!(
            path.is_file(),
            "installer must receive a fully staged asset"
        );
        assert!(!state.downloads.cancel_attempt(id, attempt));
        assert!(!state.downloads.cancel(id));
        assert!(state.install_locks.try_acquire(id).is_err());
        FINISH.add_permits(1);
        path
    };
    let (outcome, path) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(job, boundary)
    })
    .await
    .unwrap();
    let err = outcome.expect_err("cancelled installer must fail");
    assert!(state.install_locks.try_acquire(id).is_ok());
    assert!(!state.downloads.cancel_attempt(id, attempt));
    assert!(!path.exists(), "staged copy retires with the command");
    assert_eq!(dl.read_dir().unwrap().count(), 0);

    assert!(err.is_cancelled(), "unexpected err: {err:?}");
    assert_eq!(err.kind(), crate::AppErrorKind::Cancelled);
    let persisted = state
        .db()
        .unwrap()
        .get_installed_app("e2eowner/e2ecanceltool")
        .unwrap()
        .expect("record kept");
    assert_eq!(persisted.version, original.version);
    assert_eq!(persisted.install_path, original.install_path);
    assert_eq!(
        registry_state(&state, "e2eowner/e2ecanceltool"),
        Some(DownloadState::Cancelled)
    );
}

#[tokio::test]
async fn e2e_external_pm_scoop_and_homebrew_blocked_with_zero_network() {
    let cases = [
        (
            "D:\\Users\\alice\\scoop\\apps\\jbgit\\current\\jbgit.exe",
            win_host(),
            "scoop update",
        ),
        (
            "/opt/homebrew/Cellar/jbgit/1.0/bin/jbgit",
            TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
            "brew upgrade",
        ),
    ];

    for (pm_path, host, expected_cmd) in cases {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _dl, _portable) = setup_state(tmp.path());

        seed_installed(
            &state,
            InstalledApp {
                app_id: "acme/jbgit".to_string(),
                app_name: "jbgit".to_string(),
                version: "1.0.0".to_string(),
                version_source: VersionSource::Auto,
                installed_at: 1_700_000_000,
                install_method: "system_import".to_string(),
                install_scope: None,
                install_path: pm_path.to_string(),
                asset_name: "jbgit".to_string(),
                asset_sha256: String::new(),
                uninstall_command: None,
                icon: None,
                icon_bg: None,
            },
        );

        let srv = serve(|_| Reply::ok("{}")).await;
        let err = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "acme/jbgit".to_string(),
                asset_name: None,
                custom_install_dir: None,
                binding_token: None,
                allow_unverified: false,
                mode: InstallMode::Update,
                ..Default::default()
            },
            host,
        )
        .await
        .expect_err("external PM managed app must be blocked");

        let err_msg = err.to_string();
        assert!(
            err_msg.contains(expected_cmd),
            "expected `{expected_cmd}` in error `{err_msg}`"
        );
        assert_eq!(
            srv.hits(),
            0,
            "external PM block must perform zero HTTP calls"
        );
    }
}

#[test]
fn e2e_cross_platform_macos_app_and_linux_appimage_layouts_and_placement() {
    // 1. macOS existing ~/Applications/Foo.app updates in-place inside ~/Applications (not /Applications)
    let mac_host = TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64);
    let existing_mac = InstalledApp {
        app_id: "acme/foo".to_string(),
        app_name: "Foo".to_string(),
        version: "1.0.0".to_string(),
        version_source: VersionSource::Auto,
        installed_at: 1_700_000_000,
        install_method: "dmg".to_string(),
        install_scope: None,
        install_path: "/Users/alice/Applications/Foo.app".to_string(),
        asset_name: "Foo-1.0.0-arm64.dmg".to_string(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    let mac_ctx = LayoutProbeContext {
        host: mac_host,
        owned_portable_dirs: Vec::new(),
        shared_dir: PathBuf::new(),
        custom_scan_dirs: Vec::new(),
        app_tokens: vec!["foo".to_string()],
        system_import_owner: None,
    };
    let mac_layout = inspect_existing_layout(&existing_mac, &mac_ctx);
    assert!(matches!(
        mac_layout,
        InstalledLayout::MacAppBundle {
            is_yezi_managed: false,
            ..
        }
    ));

    let mac_asset = ReleaseAsset {
        upstream_id: None,
        name: "Foo-2.0.0-arm64.app.zip".to_string(),
        download_url: "https://example.com/Foo.app.zip".to_string(),
        size_bytes: 5_000_000,
        sha256: Some("a".repeat(64)),
        os: "macos".to_string(),
        arch: "aarch64".to_string(),
        kind: AssetKind::PortableZip.as_str().to_string(),
        recommended: true,
        actions: None,
    };
    let mac_plan = build_install_plan(PlanInput {
        app_id: "acme/foo",
        mode: InstallMode::Update,
        layout: &mac_layout,
        asset: &mac_asset,
        exe_disposition: None,
        host: mac_host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: Some(Path::new("/Applications")),
        explicit_asset_selected: false,
    })
    .expect("macOS .app.zip update plan must succeed");
    assert_eq!(mac_plan.target_scope, InstallScope::ExternalInplace);
    match mac_plan.strategy {
        InstallStrategy::MacAppBundleSwap {
            target_parent_dir,
            existing_bundle,
            ..
        } => {
            assert_eq!(
                target_parent_dir,
                PathBuf::from("/Users/alice/Applications")
            );
            assert_eq!(
                existing_bundle,
                Some(PathBuf::from("/Users/alice/Applications/Foo.app"))
            );
        }
        other => panic!("expected MacAppBundleSwap, got {other:?}"),
    }

    // 2. Linux AppImage update preserves exact ~/Applications/Obsidian-1.7.0.AppImage & places atomically
    let tmp = yezi_net::test_support::private_tempdir();
    let linux_apps = tmp.path().join("Applications");
    std::fs::create_dir_all(&linux_apps).unwrap();
    let existing_appimage = linux_apps.join("Obsidian-1.7.0.AppImage");
    std::fs::write(&existing_appimage, b"appimage-v1.7.0").unwrap();

    let linux_host = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    let existing_linux = InstalledApp {
        app_id: "obsidianmd/obsidian-releases".to_string(),
        app_name: "Obsidian".to_string(),
        version: "1.7.0".to_string(),
        version_source: VersionSource::Auto,
        installed_at: 1_700_000_000,
        install_method: "appimage".to_string(),
        install_scope: None,
        install_path: existing_appimage.to_string_lossy().into_owned(),
        asset_name: "Obsidian-1.7.0.AppImage".to_string(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    let linux_ctx = LayoutProbeContext {
        host: linux_host,
        owned_portable_dirs: vec![tmp.path().join("yezi-apps").join("obsidian")],
        shared_dir: PathBuf::new(),
        custom_scan_dirs: Vec::new(),
        app_tokens: vec!["obsidian".to_string()],
        system_import_owner: None,
    };
    let linux_layout = inspect_existing_layout(&existing_linux, &linux_ctx);
    assert!(matches!(
        linux_layout,
        InstalledLayout::LinuxAppImage {
            is_yezi_managed: false,
            ..
        }
    ));

    let appimage_asset = ReleaseAsset {
        upstream_id: None,
        name: "Obsidian-1.8.0.AppImage".to_string(),
        download_url: "https://example.com/Obsidian-1.8.0.AppImage".to_string(),
        size_bytes: 80_000_000,
        sha256: Some("b".repeat(64)),
        os: "linux".to_string(),
        arch: "x86_64".to_string(),
        kind: AssetKind::AppImage.as_str().to_string(),
        recommended: true,
        actions: None,
    };

    let update_plan = build_install_plan(PlanInput {
        app_id: "obsidianmd/obsidian-releases",
        mode: InstallMode::Update,
        layout: &linux_layout,
        asset: &appimage_asset,
        exe_disposition: None,
        host: linux_host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .expect("Linux external AppImage update plan");
    assert_eq!(update_plan.target_scope, InstallScope::ExternalInplace);
    match &update_plan.strategy {
        InstallStrategy::LinuxAppImagePlace {
            target_file,
            is_upgrade,
            ..
        } => {
            assert_eq!(target_file, &existing_appimage);
            assert!(*is_upgrade);
        }
        other => panic!("expected LinuxAppImagePlace, got {other:?}"),
    }

    // Exercise atomic file swap placement directly without executing the AppImage binary.
    let downloaded_new = tmp.path().join("Obsidian-1.8.0.AppImage");
    std::fs::write(&downloaded_new, b"appimage-v1.8.0").unwrap();
    let placed = inplace::atomic_swap_file(&downloaded_new, &existing_appimage)
        .expect("atomic swap AppImage file");
    assert_eq!(placed, existing_appimage);
    assert_eq!(
        std::fs::read(&existing_appimage).unwrap(),
        b"appimage-v1.8.0"
    );

    // 3. Fresh Linux AppImage install places cleanly into managed portable_dir without launching
    let fresh_portable = tmp.path().join("yezi-portable");
    let fresh_plan = build_install_plan(PlanInput {
        app_id: "obsidianmd/obsidian-releases",
        mode: InstallMode::Install,
        layout: &InstalledLayout::None,
        asset: &appimage_asset,
        exe_disposition: None,
        host: linux_host,
        custom_install_dir: None,
        portable_dir: Some(&fresh_portable.to_string_lossy()),
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .expect("fresh Linux AppImage install plan");
    assert_eq!(fresh_plan.target_scope, InstallScope::YeziPortable);
    match fresh_plan.strategy {
        InstallStrategy::LinuxAppImagePlace {
            target_file,
            is_upgrade,
            ..
        } => {
            assert!(!is_upgrade);
            assert!(target_file.starts_with(&fresh_portable));
            assert!(target_file
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(".AppImage"));
        }
        other => panic!("expected LinuxAppImagePlace, got {other:?}"),
    }
}

#[tokio::test]
async fn e2e_concurrent_install_lock_rejects_second_operation() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, _portable) = setup_state(tmp.path());
    let shared = Arc::new(state);

    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let jbgit_exe = bin_dir.join("jbgit.exe");
    let v1 = synthetic_pe(3, b"v1");
    std::fs::write(&jbgit_exe, &v1).unwrap();
    seed_installed(
        &shared,
        InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: jbgit_exe.to_string_lossy().into_owned(),
            asset_name: "jbgit-windows-amd64.exe".to_string(),
            asset_sha256: sha256_hex(&v1),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );

    bind_external_fixture(&shared, &jbgit_exe);
    let v2 = synthetic_pe(3, b"v2");
    let v2_sum = sha256_hex(&v2);
    let gate_entered = Arc::new(tokio::sync::Notify::new());
    let gate_release = Arc::new(tokio::sync::Notify::new());

    // Dedicated slow local TCP server that holds the /dl/jbgit-windows-amd64.exe request until released.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let entered_tx = gate_entered.clone();
    let release_rx = gate_release.clone();
    let v2_for_srv = v2.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut sock, _)) = listener.accept().await {
            let entered_tx = entered_tx.clone();
            let release_rx = release_rx.clone();
            let v2_bytes = v2_for_srv.clone();
            let v2_sum = v2_sum.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("");
                let origin = format!("http://{addr}");
                let body: Vec<u8> = if path == "/dl/jbgit-windows-amd64.exe" {
                    entered_tx.notify_one();
                    release_rx.notified().await;
                    v2_bytes
                } else if path == "/dl/SHA256SUMS" {
                    format!("{v2_sum}  jbgit-windows-amd64.exe\n").into_bytes()
                } else if path.contains("/releases") {
                    serde_json::json!({
                        "tag_name": "2.0.0",
                        "body": "v2",
                        "assets": [
                            {
                                "name": "jbgit-windows-amd64.exe",
                                "size": 2_000_000,
                                "browser_download_url": format!("{origin}/dl/jbgit-windows-amd64.exe")
                            },
                            {
                                "name": "jbgit-linux-amd64",
                                "size": 2_000_000,
                                "browser_download_url": format!("{origin}/dl/jbgit-linux-amd64")
                            },
                            {
                                "name": "SHA256SUMS",
                                "size": 128,
                                "browser_download_url": format!("{origin}/dl/SHA256SUMS")
                            }
                        ]
                    })
                    .to_string()
                    .into_bytes()
                } else if path.contains("/readme") {
                    b"# jbgit".to_vec()
                } else {
                    br#"{"name":"jbgit","stargazers_count":1,"forks_count":0,"default_branch":"main"}"#
                        .to_vec()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });

    let base_url = format!("http://{addr}");
    let state1 = shared.clone();
    let base1 = base_url.clone();
    let first = tokio::spawn(async move {
        install_or_update_with_sources(
            None,
            &state1,
            DetailSources {
                github_api_base: Some(&base1),
                forge: None,
            },
            InstallRequest {
                app_id: "acme/jbgit".to_string(),
                asset_name: None,
                custom_install_dir: None,
                binding_token: None,
                allow_unverified: false,
                mode: InstallMode::Update,
                ..Default::default()
            },
            win_host(),
        )
        .await
    });

    gate_entered.notified().await;

    let second_err = install_or_update_with_sources(
        None,
        &shared,
        DetailSources {
            github_api_base: Some(&base_url),
            forge: None,
        },
        InstallRequest {
            app_id: "ACME/JBGIT".to_string(),
            asset_name: None,
            custom_install_dir: None,
            binding_token: None,
            allow_unverified: false,
            mode: InstallMode::Update,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .expect_err("overlapping operation on same canonical app_id must fail");
    let second_msg = second_err.to_string();
    assert!(
        second_msg.contains("正在安装") || second_msg.contains("正在"),
        "unexpected lock error: {second_msg}"
    );

    gate_release.notify_waiters();
    let first_res = first
        .await
        .unwrap()
        .expect("first operation must finish cleanly once gate releases");
    assert_eq!(first_res.version, "2.0.0");
    assert_eq!(std::fs::read(&jbgit_exe).unwrap(), v2);
}

#[tokio::test]
async fn select_download_asset_revalidates_past_ttl_and_blocks_stale_downgrade() {
    use yezi_model::models::{AppCore, AppDetail};

    fn mk_asset(url: &str, sha256: Option<&str>) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: "app-win64.zip".to_string(),
            download_url: url.to_string(),
            size_bytes: 1024,
            sha256: sha256.map(str::to_string),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "portable_zip".to_string(),
            recommended: false,
            actions: None,
        }
    }

    fn cached_v021_detail() -> AppDetail {
        AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: "acme/tool".to_string(),
                name: "Tool".to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: "tool".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "Real tool".to_string(),
                stars: 1,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "v0.2.1".to_string(),
                category: "external".to_string(),
                category_name: "跨平台开源".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
            changelog: "## v0.2.1".to_string(),
            readme_markdown: "# Tool".to_string(),
            readme_variants: None,
            releases: vec![mk_asset(
                "https://github.com/acme/tool/releases/download/v0.2.1/app-setup.exe",
                None,
            )],
            cached_at: Some(yezi_model::now_secs()),
            is_stale: None,
            is_private: false,
        }
    }

    let state = AppState::test_with(
        Database::open_in_memory().unwrap(),
        CatalogService::new_empty(),
    );
    state
        .db()
        .unwrap()
        .save_app_detail("acme/tool", &cached_v021_detail())
        .unwrap();

    let srv_ok = serve(|req| {
        if req.contains("/releases/latest") {
            Reply::ok(
                serde_json::json!({
                    "tag_name": "v0.2.3",
                    "body": "new",
                    "assets": [
                        {
                            "name": "tool-0.2.3-setup.exe",
                            "size": 20_000_000,
                            "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3-setup.exe"
                        },
                        {
                            "name": "tool-0.2.3.dmg",
                            "size": 20_000_000,
                            "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3.dmg"
                        },
                        {
                            "name": "tool-0.2.3.AppImage",
                            "size": 20_000_000,
                            "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3.AppImage"
                        }
                    ]
                })
                .to_string(),
            )
        } else if req.contains("/readme") {
            Reply::ok("# Tool")
        } else {
            Reply::ok(
                r#"{"name":"tool","stargazers_count":7,"forks_count":3,"default_branch":"main"}"#,
            )
        }
    })
    .await;
    let host_ok = SourcesHost {
        system_tools: true,
        state: &state,
        sources: DetailSources {
            github_api_base: Some(&srv_ok.base),
            forge: None,
        },
    };
    let (detail, asset) = select_download_asset(&host_ok, "acme/tool", None, "missing asset")
        .await
        .expect("revalidation should fetch v0.2.3 asset");
    let expected_asset = match std::env::consts::OS {
        "windows" => "tool-0.2.3-setup.exe",
        "macos" => "tool-0.2.3.dmg",
        "linux" => "tool-0.2.3.AppImage",
        other => panic!("unsupported test target OS: {other}"),
    };
    assert_eq!(detail.core.latest_version, "v0.2.3");
    assert_eq!(asset.name, expected_asset);

    let state_offline = AppState::test_with(
        Database::open_in_memory().unwrap(),
        CatalogService::new_empty(),
    );
    {
        let db = state_offline.db().unwrap();
        let mut old = cached_v021_detail();
        old.releases[0].size_bytes = 20_000_000;
        db.save_app_detail("acme/tool", &old).unwrap();
        db.save_update_check(&yezi_db::UpdateCheckRow {
            item: yezi_model::models::UpdateItem {
                release_target: None,
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
                current_version: "v0.2.0".to_string(),
                latest_version: "v0.2.3".to_string(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: yezi_model::now_secs(),
        })
        .unwrap();
    }
    let srv_fail = serve(|_| Reply::status("500 Internal Server Error")).await;
    let host_fail = SourcesHost {
        system_tools: true,
        state: &state_offline,
        sources: DetailSources {
            github_api_base: Some(&srv_fail.base),
            forge: None,
        },
    };
    let err = select_download_asset(&host_fail, "acme/tool", None, "missing asset")
        .await
        .expect_err("stale fallback behind known update_results must be rejected")
        .to_string();
    assert!(err.contains("v0.2.3"), "{err}");
    assert!(err.contains("v0.2.1"), "{err}");
}

#[tokio::test]
async fn e2e_single_file_fresh_zip_in_shared_bin() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, portable_dir) = setup_state(tmp.path());
    let shared = tmp.path().join("bin");
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(shared.join("rg.exe"), b"sibling").unwrap();
    let image = synthetic_cli_with_import("VCRUNTIME140.dll");
    let zip = make_zip_bytes(&[
        ("tools/tool-1.0.0-win64.exe", &image),
        ("tools/tool-1.0.0-win64_console.exe", &image),
        ("tools/README.md", b"readme"),
        ("tools/LICENSE-MIT", b"license"),
        ("tools/doc/tool.1", b"manual"),
        ("tools/complete/_tool", b"completion"),
    ]);
    let sum = sha256_hex(&zip);
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![("tool-windows-amd64.zip", 2_000_000, zip, true)],
    })
    .await;
    let installed = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: "acme/tool".into(),
            custom_install_dir: Some(shared.to_string_lossy().into()),
            placement: InstallPlacement::Shared,
            mode: InstallMode::Install,
            ..Default::default()
        },
        win_host(),
    )
    .await
    .unwrap();
    let target = shared.join("tool.exe");
    assert_eq!(Path::new(&installed.install_path), target);
    assert_eq!(std::fs::read(&target).unwrap(), image);
    assert_eq!(std::fs::read(shared.join("rg.exe")).unwrap(), b"sibling");
    assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 2);
    assert!(!portable_dir.exists());
    let db = Database::open(tmp.path().join("lifecycle.db")).unwrap();
    let saved = db.get_installed_app("acme/tool").unwrap().unwrap();
    assert_eq!(saved.install_path, installed.install_path);
    assert_eq!(saved.asset_sha256, sum);
    let instance = db.installation("acme/tool").unwrap();
    assert_eq!(instance.layout, "single_file");
    assert_eq!(instance.ownership, "yezi");
    assert!(instance.file_proof.unwrap().contains(&sha256_hex(&image)));
}

async fn install_shared(
    state: &AppState,
    srv: &TestServer,
    dir: Option<&Path>,
) -> crate::AppResult<InstalledApp> {
    install_or_update_with_sources(
        None,
        state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: "acme/tool".into(),
            custom_install_dir: dir.map(|dir| dir.to_string_lossy().into_owned()),
            placement: InstallPlacement::Shared,
            mode: InstallMode::Install,
            ..Default::default()
        },
        win_host(),
    )
    .await
}

/// Builds and runs only this test's silent, unprivileged marker installer.
/// The downloaded file must reach the native runner despite its portable name.
#[cfg(windows)]
#[tokio::test]
#[ignore = "requires makensis.exe on PATH and executes a locally built NSIS fixture"]
async fn real_nsis_portable_name_hands_off_once_after_location_confirmation() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let marker = tmp.path().join("handoff.txt");
    std::fs::write(
        tmp.path().join("marker.nsi"),
        r#"
        Name "YeZi isolated handoff"
        OutFile "fixture.exe"
        RequestExecutionLevel user
        SilentInstall silent
        Section
            FileOpen $0 "${MARKER}" a
            FileSeek $0 0 END
            FileWrite $0 "ran"
            FileClose $0
        SectionEnd
    "#,
    )
    .unwrap();
    let output = std::process::Command::new("makensis.exe")
        .current_dir(tmp.path())
        .arg(format!("-DMARKER={}", marker.display()))
        .arg("marker.nsi")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let name = "Fixture-portable.exe";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(
            name,
            5_000_000,
            std::fs::read(tmp.path().join("fixture.exe")).unwrap(),
            true,
        )],
    })
    .await;
    let id = "acme/fixture";
    let dir = crate::services::installer_install::preview_install_dir(
        &state,
        id,
        InstallPlacement::Portable,
        None,
        &crate::models::InstallLocationAsset {
            name: name.into(),
            kind: "portable_exe".into(),
            os: "windows".into(),
        },
    )
    .unwrap()
    .unwrap()
    .path;
    let mut env = EngineEnv::from(win_host());
    env.external_evidence.located = |_, _| Some(vec![]);
    env.external_evidence.installer = |_, _| None;
    let result = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: id.into(),
            asset_name: Some(name.into()),
            expected_install_dir: Some(dir.clone()),
            ..Default::default()
        },
        env,
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(marker).unwrap_or_default(),
        "ran",
        "{result:?}"
    );
    assert!(
        matches!(result, Err(crate::AppError::InstallNeedsVerification)),
        "{result:?}"
    );
    assert!(!Path::new(&dir).exists());
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
}

#[tokio::test]
async fn portable_exe_with_installer_signature_reaches_wizard_after_preview() {
    let id = "acme/tool";
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let name = "Tool-1.0.0-portable.exe";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(name, 5_000_000, synthetic_pe(2, b"NullsoftInst"), true)],
    })
    .await;
    let asset = crate::models::InstallLocationAsset {
        name: name.into(),
        kind: "portable_exe".into(),
        os: "windows".into(),
    };
    let shown = crate::services::installer_install::preview_install_dir(
        &state,
        id,
        InstallPlacement::Portable,
        None,
        &asset,
    )
    .unwrap()
    .unwrap()
    .path;
    let env = recording_env(win_host(), |_, kind, _| {
        assert_eq!(*kind, AssetKind::SetupExe);
        Box::pin(async { Err(crate::AppError::cancelled("wizard")) })
    });
    let result = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: id.into(),
            asset_name: Some(name.into()),
            expected_install_dir: Some(shown.clone()),
            ..Default::default()
        },
        env,
    )
    .await;
    assert!(
        result.as_ref().is_err_and(|e| e.is_cancelled()),
        "{result:?}"
    );
    assert!(!Path::new(&shown).exists());
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());

    // Choosing a shared directory never authorizes a system installer.
    let dir = tmp.path().join("shared");
    std::fs::create_dir(&dir).unwrap();
    let shared = dir.display().to_string();
    let shown = crate::services::installer_install::preview_install_dir(
        &state,
        id,
        InstallPlacement::Shared,
        Some(shared.clone()),
        &asset,
    )
    .unwrap()
    .unwrap()
    .path;
    let error = install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        InstallRequest {
            app_id: id.into(),
            placement: InstallPlacement::Shared,
            custom_install_dir: Some(shared),
            asset_name: Some(name.into()),
            expected_install_dir: Some(shown),
            ..Default::default()
        },
        recording_env(win_host(), |_, _, _| panic!("unexpected installer")),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("共享目录"), "{error}");
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
}

#[tokio::test]
async fn lifecycle_guard_reviewed_location_cannot_drift_between_preview_and_install() {
    let id = "acme/tool";
    for (placement, manual) in [
        (InstallPlacement::Portable, false),
        (InstallPlacement::Portable, true),
        (InstallPlacement::Shared, false),
        (InstallPlacement::Shared, true),
    ] {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _, base) = setup_state(tmp.path());
        let chosen = tmp.path().join("chosen");
        let custom = manual.then(|| chosen.to_str().unwrap());
        let shared = tmp.path().join("bin-a");
        let other = tmp.path().join("bin-b");
        state
            .db()
            .unwrap()
            .set_setting("shared_dir", shared.to_str().unwrap())
            .unwrap();
        let asset = crate::models::InstallLocationAsset {
            name: "tool-windows-amd64.zip".into(),
            kind: "portable_zip".into(),
            os: "windows".into(),
        };
        let preview = || {
            crate::services::installer_install::preview_install_dir(
                &state,
                id,
                placement,
                custom.map(str::to_owned),
                &asset,
            )
            .unwrap()
            .unwrap()
            .path
        };
        let shown = preview();
        if placement == InstallPlacement::Shared {
            state
                .db()
                .unwrap()
                .set_setting("shared_dir", other.to_str().unwrap())
                .unwrap();
        } else {
            let occupied = Path::new(&shown);
            std::fs::create_dir_all(occupied).unwrap();
            std::fs::write(occupied.join("settings.ini"), b"mine").unwrap();
        }
        let program = synthetic_pe(3, b"tool");
        let srv = portable_release(id, "1.0.0", &[("tool.exe", &program)]).await;
        let run = |path| {
            install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&srv.base),
                    forge: None,
                },
                InstallRequest {
                    app_id: id.into(),
                    expected_install_dir: Some(path),
                    custom_install_dir: custom.map(str::to_owned),
                    placement,
                    mode: InstallMode::Install,
                    ..Default::default()
                },
                win_host(),
            )
        };
        let current = preview();
        if placement != InstallPlacement::Shared || !manual {
            assert_ne!(current, shown);
            assert!(run(shown.clone())
                .await
                .unwrap_err()
                .to_string()
                .contains("安装位置已变化"));
            assert!(
                !other.exists()
                    && !base.join("acme-tool-2").exists()
                    && !chosen.join("acme-tool-2").exists()
            );
            assert!(state
                .db()
                .unwrap()
                .get_managed_record(id)
                .unwrap()
                .is_none());
        } else {
            assert_eq!(current, shown);
        }
        let installed = run(current.clone()).await.unwrap();
        assert_eq!(
            Path::new(&installed.install_path),
            Path::new(&current).join("tool.exe")
        );
        if placement == InstallPlacement::Portable {
            assert_eq!(
                std::fs::read(Path::new(&shown).join("settings.ini")).unwrap(),
                b"mine"
            );
        }
    }
}

#[tokio::test]
async fn a_single_program_cannot_fall_back_to_an_occupied_portable_directory() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, base) = setup_state(tmp.path());
    let id = "acme/tool";
    for name in yezi_model::path_utils::fresh_dir_names(id) {
        let dir = base.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.ini"), b"mine").unwrap();
    }
    let program = synthetic_pe(3, b"tool");
    let srv = portable_release(id, "1.0.0", &[("tool.exe", &program)]).await;
    let error = install_portable(&state, &srv, id, InstallMode::Install)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("目标目录已存在"), "{error}");
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
    for name in yezi_model::path_utils::fresh_dir_names(id) {
        let dir = base.join(name);
        assert_eq!(std::fs::read(dir.join("settings.ini")).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }
    let shared = tmp.path().join("separate");
    let installed = install_shared(&state, &srv, Some(&shared)).await.unwrap();
    assert_eq!(Path::new(&installed.install_path), shared.join("tool.exe"));
}

#[tokio::test]
async fn e2e_shared_install_uses_the_configured_directory_and_keeps_existing_files() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let shared = tmp.path().join("my-bin");
    state
        .db()
        .unwrap()
        .set_setting("shared_dir", &shared.to_string_lossy())
        .unwrap();
    let image = synthetic_pe(3, b"tool");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![(
            "tool-windows-amd64.zip",
            2_000_000,
            make_zip_bytes(&[("tool.exe", &image)]),
            true,
        )],
    })
    .await;
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(shared.join("tool.exe"), b"someone else").unwrap();
    let err = install_shared(&state, &srv, None).await.unwrap_err();
    assert!(err.to_string().contains("已经有 tool.exe"), "{err}");
    assert_eq!(
        std::fs::read(shared.join("tool.exe")).unwrap(),
        b"someone else"
    );
    assert!(state
        .db()
        .unwrap()
        .get_installed_app("acme/tool")
        .unwrap()
        .is_none());

    // Without the directory, installing creates it.
    std::fs::remove_dir_all(&shared).unwrap();
    let installed = install_shared(&state, &srv, None).await.unwrap();
    assert_eq!(Path::new(&installed.install_path), shared.join("tool.exe"));
    assert_eq!(std::fs::read(shared.join("tool.exe")).unwrap(), image);

    // An installed app keeps its place.
    let err = install_shared(&state, &srv, Some(tmp.path()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("沿用现有位置"), "{err}");
}

#[tokio::test]
async fn single_file_upgrade_rejects_an_installer_with_a_runnable_helper() {
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let id = "acme/tool";
    let original = synthetic_pe(3, b"tool");
    let v1 = portable_release(id, "1.0.0", &[("tool.exe", &original)]).await;
    let app = install_shared(&state, &v1, Some(&temp.path().join("bin")))
        .await
        .unwrap();
    let receipt = state.db().unwrap().installation(id).unwrap();
    let v2 = portable_release(
        id,
        "2.0.0",
        &[
            ("setup.exe", &synthetic_pe(2, b"NullsoftInst")),
            ("helper.exe", &synthetic_pe(3, b"helper")),
        ],
    )
    .await;
    let result = install_portable(&state, &v2, id, InstallMode::Update).await;
    assert!(result.is_err(), "helper was accepted as the new program");
    assert_eq!(std::fs::read(&app.install_path).unwrap(), original);
    assert_eq!(state.db().unwrap().installation(id).unwrap(), receipt);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(id)
            .unwrap()
            .unwrap()
            .version,
        "1.0.0"
    );
}

#[tokio::test]
async fn e2e_shared_install_refuses_archives_whose_program_cannot_stand_alone() {
    let program = synthetic_pe(3, b"tool");
    let setup = synthetic_pe(2, b"NullsoftInst");
    for (entries, reason) in [
        (
            vec![
                ("version-cli.exe", program.as_slice()),
                ("helper.exe", &program),
            ],
            "多个程序（helper.exe、version-cli.exe）",
        ),
        (
            vec![
                ("tool.exe", program.as_slice()),
                ("docs/version-core.dll", b"library"),
            ],
            "docs/version-core.dll",
        ),
        (
            vec![
                ("tool.exe", program.as_slice()),
                ("version-core.dll", b"library"),
            ],
            "version-core.dll",
        ),
        (
            vec![
                ("tool.exe", program.as_slice()),
                ("lib/conpty.dll", b"library"),
            ],
            "lib/conpty.dll",
        ),
        (
            vec![("tool.exe", program.as_slice()), ("tool.pck", b"game data")],
            "tool.pck",
        ),
        (
            vec![("uv.exe", program.as_slice()), ("uvx.exe", &program)],
            "多个程序（uv.exe、uvx.exe）",
        ),
        (vec![("setup.exe", setup.as_slice())], "安装器"),
        (
            vec![("helper.exe", program.as_slice()), ("setup.exe", &setup)],
            "安装器",
        ),
        (
            vec![("helper.exe", program.as_slice()), ("README", &setup)],
            "安装器",
        ),
        (
            vec![
                ("tool.exe", program.as_slice()),
                ("bin/tool_console.exe", &program),
            ],
            "多个程序",
        ),
        (vec![("README.md", b"docs".as_slice())], "没有找到"),
    ] {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _, portable) = setup_state(tmp.path());
        let shared = tmp.path().join("bin");
        std::fs::create_dir(&shared).unwrap();
        let srv = start_mock_github(MockReleaseSpec {
            tag_name: "1.0.0",
            assets: vec![(
                "tool-windows-amd64.zip",
                2_000_000,
                make_zip_bytes(&entries),
                true,
            )],
        })
        .await;
        let err = install_shared(&state, &srv, Some(&shared))
            .await
            .unwrap_err();
        assert!(err.to_string().contains(reason), "{reason}: {err}");
        assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 0, "{reason}");
        assert!(!portable.exists());
        assert_eq!(
            registry_state(&state, "acme/tool"),
            Some(DownloadState::Error)
        );
    }
}

#[tokio::test]
async fn a_missing_self_managed_link_requires_explicit_unmanagement_before_install() {
    const ID: &str = "acme/tool";
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, portable) = setup_state(tmp.path());
    let state = Arc::new(state);
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    state
        .db()
        .unwrap()
        .set_setting("shared_dir", &bin.to_string_lossy())
        .unwrap();
    // The updater has removed the old link. Exercise inventory even on hosts
    // where tests cannot create symlinks.
    let original: InstalledApp = serde_json::from_value(serde_json::json!({
        "app_id": ID, "app_name": "Tool", "version": "1.0.0", "installed_at": 1,
        "install_method": "self_managed", "install_scope": "self_managed",
        "install_path": bin.join("tool.exe"), "asset_name": "", "asset_sha256": ""
    }))
    .unwrap();
    seed_installed(&state, original.clone());
    let instance = state.db().unwrap().installation(ID).unwrap();
    assert!(crate::services::get_installed_apps(&state)
        .await
        .unwrap()
        .is_empty());
    assert!(state.db().unwrap().get_installed_app(ID).unwrap().is_none());

    let program = synthetic_pe(3, b"tool-v2");
    let srv = portable_release(ID, "2.0.0", &[("tool.exe", &program)]).await;
    for mode in [InstallMode::Install, InstallMode::Auto, InstallMode::Update] {
        let err = install_portable(&state, &srv, ID, mode).await.unwrap_err();
        assert!(err.to_string().contains("由它自己更新"), "{mode:?}: {err}");
        let db = state.db().unwrap();
        assert_eq!(db.get_managed_record(ID).unwrap().as_ref(), Some(&original));
        assert_eq!(db.installation(ID).unwrap(), instance);
    }
    assert!(srv.requests().is_empty());
    assert!(!portable.exists());
    assert!(state.db().unwrap().uninstall_history().unwrap().is_empty());

    let links = crate::services::list_unavailable_links(&state).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].install_path, original.install_path);
    let old_id = links[0].installation_id.clone();
    assert!(crate::services::unmanage_app(&state, ID.into()).unwrap());
    seed_installed(&state, original.clone());
    assert!(crate::services::forget_unavailable_link(&state, ID, &old_id).is_err());
    let current = crate::services::list_unavailable_links(&state).unwrap();
    assert!(
        crate::services::forget_unavailable_link(&state, ID, &current[0].installation_id).unwrap()
    );
    assert!(crate::services::list_unavailable_links(&state)
        .unwrap()
        .is_empty());
    let installed = install_portable(&state, &srv, ID, InstallMode::Install)
        .await
        .unwrap();
    assert_eq!(installed.install_scope, Some(InstallScope::YeziPortable));
    assert_eq!(std::fs::read(installed.install_path).unwrap(), program);
}

#[tokio::test]
async fn e2e_single_file_reinstall_replaces_a_record_whose_program_was_deleted() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _dl, _portable) = setup_state(tmp.path());
    let shared = tmp.path().join("bin");
    std::fs::create_dir_all(&shared).unwrap();
    let image = synthetic_pe(3, b"jbgit-v0.3.2");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "v0.3.2",
        assets: vec![(
            "jbgit-v0.3.2-windows-x86_64.zip",
            2_000_000,
            make_zip_bytes(&[("jbgit.exe", image.as_slice())]),
            true,
        )],
    })
    .await;
    let install = || {
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "supermc5657/jbgit".into(),
                custom_install_dir: Some(shared.to_string_lossy().into()),
                mode: InstallMode::Install,
                ..Default::default()
            },
            win_host(),
        )
    };
    let first = install().await.unwrap();
    let target = PathBuf::from(&first.install_path);
    assert_eq!(
        state
            .db()
            .unwrap()
            .installation("supermc5657/jbgit")
            .unwrap()
            .layout,
        "single_file"
    );
    // The program is deleted outside YeZi; inventory hides the record and
    // the detail page offers "Install" again.
    std::fs::remove_file(&target).unwrap();
    state
        .db()
        .unwrap()
        .publish_inventory(&["supermc5657/jbgit".into()], &[]);
    assert!(state
        .db()
        .unwrap()
        .get_installed_app("supermc5657/jbgit")
        .unwrap()
        .is_none());

    let again = install()
        .await
        .expect("reinstalling replaces the record of the deleted program");
    assert_eq!(PathBuf::from(&again.install_path), target);
    assert_eq!(std::fs::read(&target).unwrap(), image);
    let db = Database::open(tmp.path().join("lifecycle.db")).unwrap();
    assert_eq!(db.get_managed_records().unwrap().len(), 1);
    let instance = db.installation("supermc5657/jbgit").unwrap();
    assert_eq!(instance.layout, "single_file");
    assert!(instance.file_proof.unwrap().contains(&sha256_hex(&image)));
    assert!(parked_slots(&shared).is_empty());
}

// A static x86_64 ELF with an executable section. Never executed.
fn synthetic_elf() -> Vec<u8> {
    let mut b = vec![0; 340];
    b[0..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    for (i, n) in [
        (16, 2u16),
        (18, 62),
        (52, 64),
        (54, 56),
        (56, 1),
        (58, 64),
        (60, 3),
        (62, 2),
    ] {
        b[i..i + 2].copy_from_slice(&n.to_le_bytes())
    }
    for (i, n) in [
        (20, 1u32),
        (64, 1),
        (68, 5),
        (192, 1),
        (196, 1),
        (256, 7),
        (260, 3),
    ] {
        b[i..i + 4].copy_from_slice(&n.to_le_bytes())
    }
    for (i, n) in [
        (24, 0x400140u64),
        (32, 64),
        (40, 128),
        (80, 0x400000),
        (88, 0x400000),
        (96, 321),
        (104, 321),
        (112, 4096),
        (200, 6),
        (208, 0x400140),
        (216, 320),
        (224, 1),
        (240, 1),
        (280, 321),
        (288, 17),
        (304, 1),
    ] {
        b[i..i + 8].copy_from_slice(&n.to_le_bytes())
    }
    b[321..338].copy_from_slice(b"\0.text\0.shstrtab\0");
    b
}

#[tokio::test]
async fn e2e_single_file_linux_default_and_reject_wrong_arch() {
    let tmp = yezi_net::test_support::private_tempdir();
    let host = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    for wrong_arch in [false, true] {
        let dir = tempfile::tempdir_in(tmp.path()).unwrap();
        let (state, _, portable) = setup_state(dir.path());
        let mut image = synthetic_elf();
        if wrong_arch {
            image[18] = 183
        }
        let srv = start_mock_github(MockReleaseSpec {
            tag_name: "1.0.0",
            assets: vec![("toy-linux-amd64", 2_000_000, image.clone(), true)],
        })
        .await;
        let result = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "acme/toy".into(),
                mode: InstallMode::Install,
                ..Default::default()
            },
            host,
        )
        .await;
        if wrong_arch {
            assert!(result.unwrap_err().to_string().contains("架构"));
            assert!(!portable.exists());
        } else {
            let target = PathBuf::from(result.unwrap().install_path);
            assert!(target.starts_with(portable));
            assert_eq!(target.file_name().unwrap(), "toy");
            assert_eq!(std::fs::read(&target).unwrap(), image);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    target.metadata().unwrap().permissions().mode() & 0o777,
                    0o755
                );
            }
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            {
                use crate::services::{
                    preview_action, uninstall_reviewed, LifecycleAction, UninstallOutcome,
                };
                let state = Arc::new(state);
                let adjacent = target.with_file_name("gitconfig");
                std::fs::write(&adjacent, b"my configuration").unwrap();
                let UninstallOutcome::Confirm { token, .. } =
                    uninstall_reviewed(&state, "acme/toy".into(), None, false)
                        .await
                        .unwrap()
                else {
                    panic!()
                };
                assert!(target.is_file());
                uninstall_reviewed(&state, "acme/toy".into(), Some(token), false)
                    .await
                    .unwrap();
                assert!(!target.exists());
                let row = crate::services::uninstall_history_page(&state, 0, 1)
                    .unwrap()
                    .remove(0);
                assert_eq!(row.status, "removed");
                assert!(row.backup.is_none() && !row.can_restore);
                assert!(preview_action(&state, row.id, LifecycleAction::Restore)
                    .await
                    .is_err());
                assert!(!target.exists());
                assert_eq!(std::fs::read(&adjacent).unwrap(), b"my configuration");
            }
        }
    }
}

#[tokio::test]
async fn e2e_single_file_shared_upgrade_rollback_and_retry() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, portable) = setup_state(tmp.path());
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("rg.exe"), b"sibling").unwrap();
    let target = bin.join("tool.exe");
    let v1 = synthetic_pe(3, b"original");
    let v2 = synthetic_pe(3, b"new version");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: vec![("tool-windows-amd64.exe", 2_000_000, v1.clone(), true)],
    })
    .await;
    let install = InstallRequest {
        app_id: "acme/tool".into(),
        custom_install_dir: Some(bin.to_string_lossy().into()),
        placement: InstallPlacement::Shared,
        mode: InstallMode::Install,
        ..Default::default()
    };
    install_or_update_with_sources(
        None,
        &state,
        DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
        install,
        win_host(),
    )
    .await
    .unwrap();
    let original = state.db().unwrap().installation("acme/tool").unwrap();
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(
            "tool-windows-amd64.zip",
            2_000_000,
            make_zip_bytes(&[("tool.exe", &v2), ("LICENSE", b"license")]),
            true,
        )],
    })
    .await;
    let sources = DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    let update = InstallRequest {
        app_id: "acme/tool".into(),
        mode: InstallMode::Update,
        ..Default::default()
    };
    state.db().unwrap().conn().execute_batch("CREATE TEMP TRIGGER fail_update BEFORE UPDATE ON installed_apps BEGIN SELECT RAISE(ABORT,'injected SQL failure'); END;").unwrap();
    let err = install_or_update_with_sources(None, &state, sources, update.clone(), win_host())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("injected SQL failure"), "{err}");
    assert_eq!(std::fs::read(&target).unwrap(), v1);
    assert_eq!(std::fs::read(bin.join("rg.exe")).unwrap(), b"sibling");
    assert_eq!(
        state
            .db()
            .unwrap()
            .installation("acme/tool")
            .unwrap()
            .generation,
        original.generation
    );
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("DROP TRIGGER fail_update")
        .unwrap();
    let updated = install_or_update_with_sources(None, &state, sources, update, win_host())
        .await
        .unwrap();
    let current = state.db().unwrap().installation("acme/tool").unwrap();
    assert_eq!(current.installation_id, original.installation_id);
    assert_eq!(current.generation, original.generation + 1);
    assert_eq!(current.layout, "single_file");
    assert_eq!(current.ownership, "yezi");
    assert_ne!(current.file_proof, original.file_proof);
    assert_eq!(Path::new(&updated.install_path), target);
    assert_eq!(std::fs::read(&target).unwrap(), v2);
    assert_eq!(std::fs::read(bin.join("rg.exe")).unwrap(), b"sibling");
    assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 2);
    assert!(!portable.exists());
}

#[tokio::test]
async fn e2e_single_file_rejects_layout_drift_and_ambiguous_archive_but_follows_self_updates() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, portable) = setup_state(tmp.path());
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let target = bin.join("jg.exe");
    let original = synthetic_pe(3, b"original");
    let replacement = synthetic_pe(3, b"upgrade");
    std::fs::write(&target, &original).unwrap();
    std::fs::write(bin.join("config.json"), b"user").unwrap();
    seed_installed(
        &state,
        InstalledApp {
            app_id: "acme/jbgit".into(),
            app_name: "jbgit".into(),
            version: "1.0.0".into(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".into(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: target.to_string_lossy().into_owned(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    );
    let assets = [
        (
            "tool-deps-win64.zip",
            make_zip_bytes(&[("tool.exe", &replacement), ("conpty.dll", b"required")]),
        ),
        (
            "tool-version-win64.zip",
            make_zip_bytes(&[
                ("version-cli.exe", &replacement),
                ("helper.exe", &replacement),
            ]),
        ),
        (
            "tool-sample-win64.zip",
            make_zip_bytes(&[("tool.exe", &replacement), ("core.sample.dll", b"required")]),
        ),
        (
            "tool-ambiguous-win64.zip",
            make_zip_bytes(&[("a/tool.exe", &replacement), ("b/tool.exe", &replacement)]),
        ),
        (
            "tool-hidden-win64.zip",
            make_zip_bytes(&[("tool.exe", &replacement), (".launch.json", b"required")]),
        ),
        (
            "tool-case-win64.zip",
            make_zip_bytes(&[("tool.exe", &replacement), ("TOOL.EXE", &replacement)]),
        ),
        (
            "tool-setup-win64.zip",
            make_zip_bytes(&[("setup.exe", &synthetic_pe(2, b"NullsoftInst"))]),
        ),
        (
            "tool-win64.zip",
            make_zip_bytes(&[("tool.exe", &replacement)]),
        ),
    ];
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: assets
            .iter()
            .map(|(name, data)| (*name, 2_000_000, data.clone(), true))
            .collect(),
    })
    .await;
    let request = |name: &str| {
        install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: "acme/jbgit".into(),
                mode: InstallMode::Update,
                asset_name: Some(name.into()),
                ..Default::default()
            },
            win_host(),
        )
    };
    let good = assets.last().unwrap().0;
    let unbound = request(good).await.unwrap_err();
    assert!(unbound.to_string().contains("凭据"), "{unbound}");
    bind_external_fixture(&state, &target);
    for (name, _) in &assets[..assets.len() - 1] {
        let err = request(name).await.unwrap_err();
        assert!(
            registry_state(&state, "acme/jbgit") == Some(DownloadState::Error),
            "{name}: {err}"
        );
        assert_eq!(std::fs::read(&target).unwrap(), original);
    }
    // The program's own updater swapped in a new file since it was bound.
    std::fs::rename(&target, tmp.path().join("old.exe")).unwrap();
    let self_updated = synthetic_pe(3, b"self-updated");
    std::fs::write(&target, &self_updated).unwrap();
    request(good).await.unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), replacement);
    assert_eq!(std::fs::read(tmp.path().join("old.exe")).unwrap(), original);
    assert_eq!(std::fs::read(bin.join("config.json")).unwrap(), b"user");
    assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 2);
    let current = state.db().unwrap().installation("acme/jbgit").unwrap();
    assert_eq!(current.ownership, "external");
    assert!(current.removal_grant.is_none());
    assert!(!portable.exists());
}

#[cfg(target_os = "linux")]
mod isolated_deb_facade {
    use super::*;
    use crate::installer::DebSandbox;
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    fn build(root: &Path, version: &str) -> Vec<u8> {
        build_at(root, version, "review-ide", "review-ide", "Review IDE")
    }
    fn build_at(root: &Path, version: &str, pkg: &str, exe: &str, title: &str) -> Vec<u8> {
        build_for_arch(root, version, pkg, exe, title, "all")
    }
    fn build_for_arch(
        root: &Path,
        version: &str,
        pkg: &str,
        exe: &str,
        title: &str,
        arch: &str,
    ) -> Vec<u8> {
        let tmp = yezi_net::test_support::private_tempdir();
        let src = tmp.path();
        for dir in ["DEBIAN", "usr/sbin", "usr/share/applications"] {
            fs::create_dir_all(src.join(dir)).unwrap();
        }
        fs::write(src.join("DEBIAN/control"),format!("Package: {pkg}\nVersion: {version}\nArchitecture: {arch}\nPriority: optional\nMaintainer: Test <fixture@example.invalid>\nDescription: Review IDE\n")).unwrap();
        fs::write(
            src.join("usr/sbin").join(exe),
            if exe == "new-review" {
                "#!/bin/sh\nprintf ok > new.tmp && /usr/bin/mv new.tmp new.called\n"
            } else {
                version
            },
        )
        .unwrap();
        fs::set_permissions(
            src.join("usr/sbin").join(exe),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        fs::write(
            src.join("usr/share/applications")
                .join(format!("{pkg}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={title}\nExec={exe} %U\n"),
        )
        .unwrap();
        let out = root.join("fixture.deb");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(root)
            .arg("--build")
            .arg(src)
            .arg(&out)
            .status()
            .unwrap()
            .success());
        fs::read(out).unwrap()
    }
    async fn boot(data: &Path, sandbox: &Arc<DebSandbox>) -> Arc<crate::runtime::CoreRuntime> {
        let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(data.to_owned());
        opts.register_protocol = false;
        opts.background_tasks = false;
        opts.init_logger = false;
        sandbox
            .scope(async move { crate::runtime::CoreRuntime::bootstrap(opts).unwrap() })
            .await
    }
    fn req(mode: InstallMode) -> InstallRequest {
        InstallRequest {
            app_id: "acme/review-ide".into(),
            mode,
            ..Default::default()
        }
    }
    fn independent_dpkg(sandbox: &DebSandbox, argv: &[&str]) {
        let root = sandbox.root_path();
        assert!(
            root.ends_with("isolated-root")
                && root.is_absolute()
                && root.join("var/lib/dpkg/status").is_file()
        );
        assert!(Command::new("/usr/bin/dpkg")
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("HOME", root.join("home"))
            .current_dir(root.join("work"))
            .arg(format!("--root={}", root.display()))
            .arg(format!("--admindir={}/var/lib/dpkg", root.display()))
            .arg(format!("--log={}/var/log/dpkg.log", root.display()))
            .arg("--force-not-root")
            .args(argv)
            .status()
            .unwrap()
            .success());
    }
    #[tokio::test]
    async fn real_layout_matrix_separates_launch_from_exclusive_remove_evidence() {
        for (case, logical, launch, remove) in [
            ("normal", "usr/bin/main-tool", true, true),
            ("sbin", "usr/sbin/main-tool", true, true),
            ("opt", "opt/example/main-tool", true, true),
            ("merged", "bin/main-tool", true, true),
            ("same-link", "usr/bin/main-tool", true, true),
            ("alternatives", "usr/bin/main-tool", false, false),
            ("hardlink", "usr/bin/main-tool", true, false),
            ("group-write", "usr/bin/main-tool", true, false),
        ] {
            let sandbox = DebSandbox::new().unwrap();
            let root = sandbox.root_path();
            let data = yezi_net::test_support::private_tempdir();
            let src = yezi_net::test_support::private_tempdir();
            fs::create_dir_all(src.path().join("DEBIAN")).unwrap();
            fs::write(src.path().join("DEBIAN/control"),"Package: scoped-layout\nVersion: 1.0\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: File evidence\n").unwrap();
            let packaged = src.path().join(logical);
            fs::create_dir_all(packaged.parent().unwrap()).unwrap();
            let write = |p: &Path| {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(
                    p,
                    "#!/bin/sh\nprintf ok > marker.tmp && /usr/bin/mv marker.tmp marker\n",
                )
                .unwrap();
                fs::set_permissions(
                    p,
                    fs::Permissions::from_mode(if case == "group-write" { 0o775 } else { 0o755 }),
                )
                .unwrap();
            };
            match case {
                "same-link" => {
                    write(&src.path().join("opt/example/owned"));
                    std::os::unix::fs::symlink("../../opt/example/owned", &packaged).unwrap();
                }
                "alternatives" => {
                    write(&root.join("opt/companion/external"));
                    fs::create_dir_all(root.join("etc/alternatives")).unwrap();
                    std::os::unix::fs::symlink(
                        "../../opt/companion/external",
                        root.join("etc/alternatives/companion"),
                    )
                    .unwrap();
                    std::os::unix::fs::symlink("../../etc/alternatives/companion", &packaged)
                        .unwrap();
                }
                "hardlink" => {
                    write(&packaged);
                    fs::hard_link(&packaged, src.path().join("usr/bin/another-name")).unwrap();
                }
                "merged" => {
                    fs::create_dir_all(root.join("usr/bin")).unwrap();
                    std::os::unix::fs::symlink("usr/bin", root.join("bin")).unwrap();
                    write(&packaged);
                }
                _ => write(&packaged),
            }
            let desktops = src.path().join("usr/share/applications");
            fs::create_dir_all(&desktops).unwrap();
            fs::write(
                desktops.join("layout.desktop"),
                format!("[Desktop Entry]\nType=Application\nName=Review IDE\nExec=/{logical} %U\n"),
            )
            .unwrap();
            let archive = root.join("layout.deb");
            assert!(Command::new("/usr/bin/dpkg-deb")
                .arg("--build")
                .arg(src.path())
                .arg(&archive)
                .status()
                .unwrap()
                .success());
            let site = start_mock_github_logged(
                MockReleaseSpec {
                    tag_name: "1.0",
                    assets: vec![(
                        "scoped-layout_1.0_all.deb",
                        5_000_000,
                        fs::read(&archive).unwrap(),
                        true,
                    )],
                },
                None,
                false,
            )
            .await;
            let rt = boot(data.path(), &sandbox).await;
            let result = DEB_API
                .scope(
                    site.base,
                    sandbox.scope(rt.installer().install_app_attempt(
                        req(InstallMode::Install),
                        None,
                        Some(1),
                    )),
                )
                .await;
            let id = "acme/review-ide";
            if !launch {
                assert!(result.is_err(), "{case}: {result:?}");
                assert!(rt.installer().launch_app(id).await.is_err());
                assert!(rt
                    .installer()
                    .uninstall_reviewed(id, None, false)
                    .await
                    .is_err());
                assert!(!root.join("opt/companion/marker").exists());
                continue;
            }
            let app = result.unwrap_or_else(|e| panic!("{case}: {e}"));
            assert!(rt.installer().launch_app(id).await.unwrap(), "{case}");
            let marker = Path::new(&app.install_path)
                .parent()
                .unwrap()
                .join("marker");
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                while !marker.exists() {
                    tokio::task::yield_now().await
                }
            })
            .await
            .unwrap();
            let preview = rt.installer().uninstall_reviewed(id, None, false).await;
            if remove {
                let Ok(crate::services::UninstallOutcome::Confirm { token, .. }) = preview else {
                    panic!("{case}: {preview:?}")
                };
                assert!(
                    matches!(
                        rt.installer()
                            .uninstall_reviewed(id, Some(token), false)
                            .await
                            .unwrap(),
                        crate::services::UninstallOutcome::Done { .. }
                    ),
                    "{case}"
                );
            } else {
                assert!(preview.is_err(), "{case}: {preview:?}");
                assert!(root.join(logical).exists());
            }
        }
    }

    #[tokio::test]
    async fn consent_uses_live_equal_size_status_and_rejects_protected_or_dependent_packages() {
        let s = DebSandbox::new().unwrap();
        let root = s.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let rt = boot(data.path(), &s).await;
        let id = "acme/review-ide";
        // Every protected package below exists only in the disposable dpkg root.
        // Exercise read-only consent for those cases; never invoke removal.
        let make = |name: &str, ver: &str, extra: &str| {
            let tmp = yezi_net::test_support::private_tempdir();
            let src = tmp.path();
            for d in ["DEBIAN", "usr/sbin", "usr/share/applications"] {
                fs::create_dir_all(src.join(d)).unwrap();
            }
            fs::write(src.join("DEBIAN/control"),format!("Package: {name}\nVersion: {ver}\nArchitecture: all\n{extra}Maintainer: Test <test@example.invalid>\nDescription: Independent consent fixture\n")).unwrap();
            let bin = src.join("usr/sbin").join(name);
            fs::write(&bin, b"#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(src.join("usr/share/applications").join(format!("{name}.desktop")),format!("[Desktop Entry]\nType=Application\nName=Review IDE\nExec=/usr/sbin/{name} %U\n")).unwrap();
            let p = root.join(format!("{name}-{ver}.deb"));
            assert!(Command::new("/usr/bin/dpkg-deb")
                .arg("--build")
                .arg(src)
                .arg(&p)
                .status()
                .unwrap()
                .success());
            p
        };
        let base = make("review-ide", "1.1", "");
        let site = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "1.1",
                assets: vec![(
                    "review-ide_1.1_all.deb",
                    5_000_000,
                    fs::read(&base).unwrap(),
                    true,
                )],
            },
            None,
            false,
        )
        .await;
        DEB_API
            .scope(
                site.base.clone(),
                s.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(1),
                )),
            )
            .await
            .unwrap();
        let status = root.join("var/lib/dpkg/status");
        let fixed =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let stamp = || {
            fs::File::options()
                .write(true)
                .open(&status)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(fixed))
                .unwrap();
            fs::metadata(&status).unwrap().len()
        };
        let length = stamp();
        use crate::services::UninstallOutcome;
        let UninstallOutcome::Confirm { token: remove, .. } = rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(rt
            .installer()
            .uninstall_reviewed(id, Some(remove), true)
            .await
            .is_err());
        let UninstallOutcome::Confirm { token: old, .. } = rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        let next = make("review-ide", "1.2", "");
        independent_dpkg(&s, &["-i", "--", next.to_str().unwrap()]);
        assert_eq!(length, stamp());
        assert!(rt
            .installer()
            .uninstall_reviewed(id, Some(old), false)
            .await
            .is_err());
        assert_eq!(
            rt.installer().get_installed_apps().await.unwrap()[0].version,
            "1.2"
        );
        let UninstallOutcome::Confirm { .. } = rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        let consumer = make("locked-consumer", "1.0", "Depends: review-ide\n");
        independent_dpkg(&s, &["-i", "--", consumer.to_str().unwrap()]);
        assert!(rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap_err()
            .to_string()
            .contains("依赖"));
        independent_dpkg(&s, &["--remove", "--", "locked-consumer"]);
        // Exercise each policy independently. Only request previews.
        for (v, flags) in [("1.3", "Protected: yes\n"), ("1.4", "Essential: yes\n")] {
            let package = make("review-ide", v, flags);
            independent_dpkg(&s, &["-i", "--", package.to_str().unwrap()]);
            rt.installer().get_installed_apps().await.unwrap();
            let before = fs::read(root.join("var/log/dpkg.log")).unwrap();
            assert!(rt
                .installer()
                .uninstall_reviewed(id, None, false)
                .await
                .is_err());
            assert_eq!(fs::read(root.join("var/log/dpkg.log")).unwrap(), before);
        }
    }
    #[tokio::test]
    async fn curated_gui_cli_hidden_launcher_and_legacy_reader_remain_separate() {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let rt = boot(data.path(), &sandbox).await;
        let id = "stablyai/orca";
        if rt.state.catalog.get_catalog_item(id).is_none() {
            let seed: Vec<yezi_model::CatalogItem> =
                serde_json::from_str(crate::config::embedded_catalog_json()).unwrap();
            rt.state
                .catalog
                .set_collected_items(seed.into_iter().filter(|c| c.id == id).collect());
        }
        let c = rt.state.catalog.get_catalog_item(id).unwrap();
        assert!(c.get_native_identifiers().iter().any(|v| v == "orca-ide"));
        let make = |pkg: &str, kind: &str, ver: &str| {
            let tmp = yezi_net::test_support::private_tempdir();
            let src = tmp.path();
            for d in ["DEBIAN", "usr/bin", "usr/share/applications", "opt/atelier"] {
                fs::create_dir_all(src.join(d)).unwrap();
            }
            fs::write(src.join("DEBIAN/control"),format!("Package: {pkg}\nVersion: {ver}\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: Read-only fixture\n")).unwrap();
            let bin = |rel: &str, key: &str| {
                let p = src.join(rel);
                fs::write(&p,format!("#!/bin/sh\nprintf ok > '{key}.tmp' && /usr/bin/mv '{key}.tmp' '{key}.called'\n")).unwrap();
                fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
            };
            if kind == "reader" {
                bin("usr/bin/orca", "reader");
                fs::write(
                    src.join("usr/share/applications/speech.desktop"),
                    "[Desktop Entry]\nType=Application\nName=Orca\nExec=orca %U\n",
                )
                .unwrap();
            } else {
                bin("usr/bin/orca-ide", "cli");
                if kind == "gui" {
                    bin("opt/atelier/editor", "gui");
                    fs::write(src.join("usr/share/applications/workshop.desktop"),"[Desktop Entry]\nType=Application\nName=Orca\nExec=/opt/atelier/editor %U\n").unwrap();
                    fs::write(src.join("usr/share/applications/internal.desktop"),"[Desktop Entry]\nType=Application\nName=Internal\nNoDisplay=true\nExec=orca --hidden\n").unwrap();
                }
            }
            let file = root.join(format!("{kind}-{ver}.deb"));
            assert!(Command::new("/usr/bin/dpkg-deb")
                .arg("--build")
                .arg(src)
                .arg(&file)
                .status()
                .unwrap()
                .success());
            file
        };
        let reader = make("orca", "reader", "1.0");
        independent_dpkg(&sandbox, &["-i", "--", reader.to_str().unwrap()]);
        let wire = include_str!("../tests/fixtures/048_orca_import_requests.json");
        let selected = |index: usize| {
            let mut requests: Vec<crate::scanner::ImportAppRequest> =
                serde_json::from_str(wire).unwrap();
            let mut request = requests.swap_remove(index);
            let relative = request
                .install_path
                .as_deref()
                .unwrap()
                .trim_start_matches('/');
            request.install_path = Some(root.join(relative).display().to_string());
            request
        };
        assert!(rt
            .scanner()
            .import_matched_apps(vec![selected(2)])
            .await
            .is_err());
        let gui = make("atelier-editor", "gui", "1.0");
        independent_dpkg(&sandbox, &["-i", "--", gui.to_str().unwrap()]);
        let dpkg_log = root.join("var/log/dpkg.log");
        let before = fs::read_to_string(&dpkg_log).unwrap();
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![selected(1)])
                .await
                .unwrap(),
            1
        );
        assert!(rt.installer().launch_app(id).await.unwrap());
        let cli = root.join("usr/bin/cli.called");
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !cli.exists() {
                tokio::task::yield_now().await
            }
        })
        .await
        .unwrap();
        assert!(!root.join("usr/bin/reader.called").exists());
        assert!(!root.join("opt/atelier/gui.called").exists());
        let mut legacy = rt
            .state
            .db()
            .unwrap()
            .get_managed_record(id)
            .unwrap()
            .unwrap();
        assert!(rt.installer().unmanage_app(id).unwrap());
        // A genuine pre-receipt row may contain the generic repo path, even
        // when the system reader has exactly the same displayed name.
        legacy.install_path = root.join("usr/bin/orca").display().to_string();
        {
            let db = rt.state.db().unwrap();
            crate::installer::managed::record_installed(&db, &legacy).unwrap();
        }
        assert!(rt.installer().launch_app(id).await.is_err());
        assert!(rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .is_err());
        assert!(!root.join("usr/bin/reader.called").exists());
        rt.installer().unmanage_app(id).unwrap();
        // Restore the user's verified GUI and then exercise the real update,
        // reviewed removal, and recovery paths. Only atelier-editor may change.
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![selected(0)])
                .await
                .unwrap(),
            1
        );
        let upgraded = make("atelier-editor", "gui", "2.0");
        let site = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0",
                assets: vec![(
                    "atelier-editor_2.0_all.deb",
                    5_000_000,
                    fs::read(&upgraded).unwrap(),
                    true,
                )],
            },
            None,
            false,
        )
        .await;
        let res = DEB_API
            .scope(
                site.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    InstallRequest {
                        app_id: id.into(),
                        asset_name: Some("atelier-editor_2.0_all.deb".into()),
                        ..req(InstallMode::Update)
                    },
                    None,
                    Some(2),
                )),
            )
            .await
            .unwrap();
        assert_eq!(res.version, "2.0");
        let preview = rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap();
        let crate::services::UninstallOutcome::Confirm { token, .. } = preview else {
            panic!("missing removal consent")
        };
        assert!(matches!(
            rt.installer()
                .uninstall_reviewed(id, Some(token), false)
                .await
                .unwrap(),
            crate::services::UninstallOutcome::Done { .. }
        ));
        assert!(!root.join("opt/atelier/editor").exists());
        assert!(root.join("usr/bin/orca").is_file());
        assert!(!root.join("usr/bin/reader.called").exists());
        assert!(rt
            .scanner()
            .import_matched_apps(vec![selected(2)])
            .await
            .is_err());
        let only = make("atelier-editor", "cli", "2.0");
        independent_dpkg(&sandbox, &["-i", "--", only.to_str().unwrap()]);
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![selected(1)])
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            rt.installer().get_installed_apps().await.unwrap()[0].install_path,
            root.join("usr/bin/orca-ide").display().to_string()
        );
        assert!(root.join("usr/bin/orca").is_file());
        let log = fs::read_to_string(dpkg_log).unwrap();
        let actions = log.strip_prefix(&before).unwrap();
        assert!(
            !actions.lines().any(|line| line
                .split_ascii_whitespace()
                .any(|entry| entry == "orca:all")),
            "{actions}"
        );
    }

    #[tokio::test]
    async fn imported_ide_never_rebinds_to_another_package_with_the_repo_name() {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let rt = boot(data.path(), &sandbox).await;
        let import = |app: &str, name: &str, binary: &str| crate::scanner::ImportAppRequest {
            expected_link_target: None,
            deb_entry_choice: None,
            app_id: app.into(),
            app_name: name.into(),
            version: "1.0".into(),
            install_path: Some(root.join("usr/sbin").join(binary).display().to_string()),
            uninstall_command: None,
            installed_at: Some(10),
            install_method: None,
            package_name: None,
        };
        let id = "local-studio/orca";
        for (pkg, exe, name) in [
            ("orca", "orca", "Orca Screen Reader"),
            ("native-editor", "orca-ide", "Orca IDE"),
            ("studio-pack", "sketch-app", "Paper Cut"),
        ] {
            let archive = root.join(format!("{pkg}.deb"));
            fs::write(&archive, build_at(root, "1.0", pkg, exe, name)).unwrap();
            independent_dpkg(&sandbox, &["-i", "--", archive.to_str().unwrap()]);
        }
        assert!(rt
            .scanner()
            .import_matched_apps(vec![import(id, "Orca IDE", "orca")])
            .await
            .is_err());
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![
                    import(id, "Orca IDE", "orca-ide"),
                    import("other/canvas", "Paper Cut", "sketch-app")
                ])
                .await
                .unwrap(),
            2
        );
        let reads = sandbox.inventory_reads();
        let rows = rt.installer().get_installed_apps().await.unwrap();
        assert_eq!(
            sandbox.inventory_reads() - reads,
            1,
            "two imported packages share a single whole-status snapshot"
        );
        assert!(rows
            .iter()
            .any(|r| r.app_id == id && r.install_path.ends_with("/orca-ide")));
        assert!(rows
            .iter()
            .any(|r| r.app_id == "other/canvas" && r.install_path.ends_with("/sketch-app")));
        independent_dpkg(&sandbox, &["--remove", "--", "native-editor"]);
        let os_log = root.join("var/log/dpkg.log");
        let snapshot = fs::read(&os_log).unwrap();
        assert!(!rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|r| r.app_id == id));
        assert!(rt.installer().launch_app(id).await.is_err());
        let preview = rt.installer().uninstall_reviewed(id, None, false).await;
        assert!(!matches!(
            preview,
            Ok(crate::services::UninstallOutcome::Confirm { .. })
        ));
        let request = InstallRequest {
            app_id: id.into(),
            ..req(InstallMode::Update)
        };
        let result = rt
            .installer()
            .install_app_attempt(request, None, Some(1))
            .await;
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(root.join("usr/sbin/orca")).unwrap(),
            "1.0"
        );
        assert_eq!(fs::read(&os_log).unwrap(), snapshot);
        independent_dpkg(
            &sandbox,
            &["-i", "--", root.join("native-editor.deb").to_str().unwrap()],
        );
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|r| r.app_id == id && r.install_path.ends_with("/orca-ide")));
    }
    #[tokio::test]
    async fn registered_foreign_deb_keeps_its_identity_across_a_renamed_release_asset() {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let native = String::from_utf8(
            Command::new("/usr/bin/dpkg")
                .arg("--print-architecture")
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        let native = native.trim();
        let foreign = if native == "arm64" { "amd64" } else { "arm64" };
        // --add-architecture can run host pkg-config hooks even with --root.
        // Seed only the disposable dpkg database, with its native architecture first.
        fs::write(
            root.join("var/lib/dpkg/arch"),
            format!("{native}\n{foreign}\n"),
        )
        .unwrap();
        let log = RequestLog::default();
        let rt = boot(data.path(), &sandbox).await;
        // An architecture-neutral asset filename can contain a registered foreign package.
        // On every later update the original package control architecture is authoritative.
        let first = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "1.0",
                assets: vec![(
                    "OldBrand_1.0_all.deb",
                    5000000,
                    build_for_arch(
                        root,
                        "1.0",
                        "review-ide",
                        "review-ide",
                        "Review IDE",
                        foreign,
                    ),
                    true,
                )],
            },
            Some(log.clone()),
            false,
        )
        .await;
        DEB_API
            .scope(
                first.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(1),
                )),
            )
            .await
            .unwrap();
        let wanted = format!("NewBrand_2.0_{foreign}.deb");
        let wrong = format!("NewBrand_2.0_{native}.deb");
        let second = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0",
                assets: vec![
                    (
                        wrong.as_str(),
                        5000000,
                        build_for_arch(
                            root,
                            "2.0",
                            "review-ide",
                            "review-ide",
                            "Review IDE",
                            native,
                        ),
                        true,
                    ),
                    (
                        wanted.as_str(),
                        5000000,
                        build_for_arch(
                            root,
                            "2.0",
                            "review-ide",
                            "review-ide",
                            "Review IDE",
                            foreign,
                        ),
                        true,
                    ),
                ],
            },
            Some(log.clone()),
            false,
        )
        .await;
        DEB_API
            .scope(
                second.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Update),
                    None,
                    Some(2),
                )),
            )
            .await
            .unwrap();
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.starts_with(&format!("GET /dl/{wanted} "))));
        assert!(!log
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.starts_with(&format!("GET /dl/{wrong} "))));
        let snapshot = fs::read(root.join("var/log/dpkg.log")).unwrap();
        let maybe = format!("AnotherName_3.0_{foreign}.deb");
        let other = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "3.0",
                assets: vec![(
                    maybe.as_str(),
                    5000000,
                    build_for_arch(
                        root,
                        "3.0",
                        "different-product",
                        "other",
                        "Other Product",
                        foreign,
                    ),
                    true,
                )],
            },
            Some(log.clone()),
            false,
        )
        .await;
        let result = DEB_API
            .scope(
                other.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Update),
                    None,
                    Some(3),
                )),
            )
            .await;
        assert!(result.is_err());
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.starts_with(&format!("GET /dl/{maybe} "))));
        assert_eq!(fs::read(root.join("var/log/dpkg.log")).unwrap(), snapshot);
        assert_eq!(
            rt.installer().get_installed_apps().await.unwrap()[0].version,
            "2.0"
        );
        // After the brand changed once, do not guess between unrelated new brands,
        // nor silently switch an established product to a different edition.
        for (attempt, names) in [
            (
                4,
                vec![
                    format!("BrandA_4.0_{foreign}.deb"),
                    format!("BrandB_4.0_{foreign}.deb"),
                ],
            ),
            (5, vec![format!("NewBrand-enterprise_5.0_{foreign}.deb")]),
        ] {
            let releases = names
                .iter()
                .map(|n| (n.as_str(), 5_000_000, vec![], true))
                .collect();
            let gh = start_mock_github_logged(
                MockReleaseSpec {
                    tag_name: "5.0",
                    assets: releases,
                },
                Some(log.clone()),
                false,
            )
            .await;
            let r = DEB_API
                .scope(
                    gh.base.clone(),
                    sandbox.scope(rt.installer().install_app_attempt(
                        req(InstallMode::Update),
                        None,
                        Some(attempt),
                    )),
                )
                .await;
            assert!(r.is_err(), "{names:?}");
            for n in &names {
                assert!(!log
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|s| s.starts_with(&format!("GET /dl/{n} "))));
            }
            assert_eq!(fs::read(root.join("var/log/dpkg.log")).unwrap(), snapshot);
        }
    }
    #[tokio::test]
    async fn inventory_tracks_external_package_upgrade_entry_change_and_removal() {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let release = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "1.0",
                assets: vec![(
                    "review-ide_1.0_all.deb",
                    5_000_000,
                    build(root, "1.0"),
                    true,
                )],
            },
            None,
            false,
        )
        .await;
        let rt = boot(data.path(), &sandbox).await;
        DEB_API
            .scope(
                release.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(2),
                )),
            )
            .await
            .unwrap();
        use crate::services::UninstallOutcome;
        let UninstallOutcome::Confirm { token, .. } = rt
            .installer()
            .uninstall_reviewed("acme/review-ide", None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        let new_release = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "9.0",
                assets: vec![(
                    "review-ide_9.0_all.deb",
                    5_000_000,
                    build(root, "9.0"),
                    true,
                )],
            },
            Some(RequestLog::default()),
            false,
        )
        .await;
        let newer = DetailSources {
            github_api_base: Some(&new_release.base),
            forge: None,
        };
        assert_eq!(
            crate::services::updates_check::check_for_updates_inner(&rt.state, true, newer)
                .await
                .unwrap()
                .items
                .len(),
            1
        );
        assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
        let path = root.join("new.deb");
        fs::write(
            &path,
            build_at(root, "3.0", "review-ide", "new-review", "Review IDE"),
        )
        .unwrap();
        independent_dpkg(&sandbox, &["-i", "--", path.to_str().unwrap()]);
        let rows = rt.installer().get_installed_apps().await.unwrap();
        assert_eq!(rows[0].version, "3.0");
        assert!(rows[0].install_path.ends_with("/new-review"));
        assert!(rows[0].asset_sha256.is_empty());
        assert!(rt.updates().get_cached_updates().unwrap().is_empty());
        assert!(rt.installer().launch_app("acme/review-ide").await.unwrap());
        let marker = root.join("usr/sbin/new.called");
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        assert!(rt
            .installer()
            .uninstall_reviewed("acme/review-ide", Some(token), false)
            .await
            .is_err());
        let rev = rt
            .state
            .db()
            .unwrap()
            .installation_revision("acme/review-ide")
            .unwrap();
        independent_dpkg(&sandbox, &["-i", "--", path.to_str().unwrap()]);
        rt.installer().get_installed_apps().await.unwrap();
        assert!(
            rt.state
                .db()
                .unwrap()
                .installation_revision("acme/review-ide")
                .unwrap()
                > rev
        );
        independent_dpkg(&sandbox, &["--remove", "--", "review-ide"]);
        let stale = root.join("usr/sbin/new-review");
        fs::create_dir_all(stale.parent().unwrap()).unwrap();
        fs::write(&stale, "unrelated").unwrap();
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        assert!(rt.installer().launch_app("acme/review-ide").await.is_err());
        assert_eq!(fs::read_to_string(stale).unwrap(), "unrelated");
        drop(rt);
        let rt = boot(data.path(), &sandbox).await;
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        independent_dpkg(&sandbox, &["-i", "--", path.to_str().unwrap()]);
        assert_eq!(
            rt.installer().get_installed_apps().await.unwrap()[0].version,
            "3.0"
        );
        let id = "acme/review-ide";
        let gone = rt.state.db().unwrap().installation_revision(id).unwrap();
        let UninstallOutcome::Confirm { token: remove, .. } = rt
            .installer()
            .uninstall_reviewed(id, None, false)
            .await
            .unwrap()
        else {
            panic!()
        };
        let UninstallOutcome::Confirm { token: purge, .. } = rt
            .installer()
            .uninstall_reviewed(id, None, true)
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(rt
            .installer()
            .uninstall_reviewed(id, Some(remove), false)
            .await
            .is_err());
        // A rejected stale confirmation must not authorize removal of anything;
        // issue a new preview for the actual currently installed package.
        let fresh = rt
            .installer()
            .uninstall_reviewed(id, None, true)
            .await
            .unwrap();
        let UninstallOutcome::Confirm { token: current, .. } = fresh else {
            panic!()
        };
        assert_ne!(purge, current);
        assert!(matches!(
            rt.installer()
                .uninstall_reviewed(id, Some(current), true)
                .await
                .unwrap(),
            UninstallOutcome::Done { .. }
        ));
        assert!(!root.join("usr/sbin/new-review").exists());
        assert!(rt.state.db().unwrap().installation_revision(id).unwrap() > gone);
        independent_dpkg(&sandbox, &["-i", "--", path.to_str().unwrap()]);
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        let req = crate::scanner::ImportAppRequest {
            expected_link_target: None,
            deb_entry_choice: None,
            app_id: id.into(),
            app_name: "Review IDE".into(),
            version: "3.0".into(),
            install_path: Some(root.join("usr/sbin/new-review").display().to_string()),
            installed_at: None,
            uninstall_command: None,
            install_method: None,
            package_name: Some("review-ide:all".into()),
        };
        assert_eq!(
            rt.scanner().import_matched_apps(vec![req]).await.unwrap(),
            1
        );
        assert!(rt.installer().unmanage_app(id).unwrap());
        drop(rt);
        let rt = boot(data.path(), &sandbox).await;
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        assert!(root.join("usr/sbin/new-review").is_file());
    }
    #[tokio::test]
    async fn reopened_partial_deb_repair_accepts_one_concurrent_request_and_restores_real_actions()
    {
        let s = DebSandbox::new().unwrap();
        let root = s.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let base = root.join("before.deb");
        fs::write(
            &base,
            build_at(root, "1.0", "review-ide", "new-review", "Review IDE"),
        )
        .unwrap();
        let src = root.join("repair-src");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .arg("-R")
            .arg(base)
            .arg(&src)
            .status()
            .unwrap()
            .success());
        let control = src.join("DEBIAN/control");
        let c = fs::read_to_string(&control).unwrap();
        fs::write(control, format!("{c}Depends: repair-addon\n")).unwrap();
        let main = root.join("original.deb");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .arg("--build")
            .arg(&src)
            .arg(&main)
            .status()
            .unwrap()
            .success());
        let requests = RequestLog::default();
        let site = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0",
                assets: vec![(
                    "review-ide_2.0_all.deb",
                    5_000_000,
                    fs::read(main).unwrap(),
                    true,
                )],
            },
            Some(requests.clone()),
            false,
        )
        .await;
        let first = boot(data.path(), &s).await;
        let initial_error = DEB_API
            .scope(
                site.base.clone(),
                s.scope(first.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(7),
                )),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(
            initial_error.contains("部分安装") && initial_error.contains("repair-addon"),
            "{initial_error}"
        );
        assert!(first
            .state
            .db()
            .unwrap()
            .uninstall_history()
            .unwrap()
            .iter()
            .filter_map(|row| serde_json::from_str::<serde_json::Value>(row).ok())
            .any(|row| row["status"] == "needs_review"
                && row["target"]
                    .as_str()
                    .is_some_and(|text| text.contains("repair-addon"))));
        assert!(first
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        drop(first);
        let rt = boot(data.path(), &s).await;
        let log = root.join("var/log/dpkg.log");
        let before_blocked = fs::read_to_string(&log).unwrap();
        let remote_before = requests.lock().unwrap().len();
        let blocked = DEB_API
            .scope(
                site.base.clone(),
                s.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(71),
                )),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(
            blocked.contains("repair-addon") && blocked.contains("未启动安装器"),
            "{blocked}"
        );
        assert_eq!(fs::read_to_string(&log).unwrap(), before_blocked);
        assert_eq!(requests.lock().unwrap().len(), remote_before);
        let dep = root.join("repair-addon.deb");
        fs::write(
            &dep,
            build_at(root, "1.0", "repair-addon", "repair-addon", "Repair Addon"),
        )
        .unwrap();
        independent_dpkg(&s, &["-i", "--", dep.to_str().unwrap()]);
        let before = fs::read_to_string(&log).unwrap();
        let f = rt.installer();
        let fix = |attempt| {
            DEB_API.scope(
                site.base.clone(),
                s.scope(f.install_app_attempt(req(InstallMode::Install), None, Some(attempt))),
            )
        };
        let (a, b) = tokio::join!(fix(8), fix(9));
        assert_eq!(
            usize::from(a.is_ok()) + usize::from(b.is_ok()),
            1,
            "{a:?} {b:?}"
        );
        let err = a.as_ref().err().or(b.as_ref().err()).unwrap().to_string();
        assert!(
            err.contains("使用") || err.contains("进行") || err.contains("忙"),
            "{err}"
        );
        let delta = fs::read_to_string(log).unwrap();
        let delta = delta.strip_prefix(&before).unwrap();
        assert_eq!(
            delta
                .lines()
                .filter(|l| l.contains(" configure review-ide:all "))
                .count(),
            1,
            "{delta}"
        );
        let id = "acme/review-ide";
        let rows = f.get_installed_apps().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].version, "1.0");
        assert!(f.launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !root.join("usr/sbin/new.called").exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(crate::services::updates_check::check_for_updates_inner(
            &rt.state,
            true,
            DetailSources {
                github_api_base: Some(&site.base),
                forge: None
            }
        )
        .await
        .unwrap()
        .items
        .is_empty());
        assert!(matches!(
            f.uninstall_reviewed(id, None, false).await.unwrap(),
            crate::services::UninstallOutcome::Confirm { .. }
        ));
        assert!(rt
            .state
            .db()
            .unwrap()
            .deb_pending_intents()
            .unwrap()
            .is_empty());
    }
    #[tokio::test]
    async fn outside_configured_same_version_rebuild_is_not_a_deployed_release() {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let rt = boot(data.path(), &sandbox).await;
        let archive = root.join("external.deb");
        fs::write(&archive, build(root, "1:1.5.0-2")).unwrap();
        let layer = root.join("incoming");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .arg("-R")
            .arg(&archive)
            .arg(&layer)
            .status()
            .unwrap()
            .success());
        let control = layer.join("DEBIAN/control");
        let mut metadata = fs::read_to_string(&control).unwrap();
        metadata.push_str("Depends: private-missing-dependency\n");
        fs::write(control, metadata).unwrap();
        let signed = root.join("published.deb");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .arg("--build")
            .arg(layer)
            .arg(&signed)
            .status()
            .unwrap()
            .success());
        let original = fs::read(&signed).unwrap();
        assert_ne!(
            sha256_hex(&original),
            sha256_hex(&fs::read(&archive).unwrap())
        );
        let site = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0",
                assets: vec![("review-ide_2.0_all.deb", 5_000_000, original, true)],
            },
            Some(RequestLog::default()),
            false,
        )
        .await;
        let facade = rt.installer();
        let install = |attempt| {
            DEB_API.scope(
                site.base.clone(),
                sandbox.scope(facade.install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(attempt),
                )),
            )
        };
        assert!(install(1)
            .await
            .unwrap_err()
            .to_string()
            .contains("部分安装"));
        independent_dpkg(&sandbox, &["-i", "--", archive.to_str().unwrap()]);
        let log = fs::read(root.join("var/log/dpkg.log")).unwrap();
        let app = install(2).await.unwrap();
        assert_eq!(app.version, "1.5.0");
        assert!(app.asset_sha256.is_empty() && app.asset_name.is_empty());
        assert_eq!(
            rt.state.db().unwrap().deployed_deb_release(&app).unwrap(),
            None
        );
        assert_eq!(fs::read(root.join("var/log/dpkg.log")).unwrap(), log);
        let source = DetailSources {
            github_api_base: Some(&site.base),
            forge: None,
        };
        let updates =
            crate::services::updates_check::check_for_updates_inner(&rt.state, true, source)
                .await
                .unwrap()
                .items;
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].latest_version, "2.0");
        assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
    }
    #[tokio::test]
    async fn release_rebuilds_track_raw_date_prerelease_and_packaging_revisions() {
        let s = DebSandbox::new().unwrap();
        let data = yezi_net::test_support::private_tempdir();
        let root = s.root_path();
        let rt = boot(data.path(), &s).await;
        for (i, (raw, display)) in [
            ("1:2026-03-15~rc.1-1", "2026-03-15~rc.1"),
            ("1:2026-03-15-1", "2026-03-15"),
            ("1:2026-03-15-2", "2026-03-15"),
        ]
        .into_iter()
        .enumerate()
        {
            let log = RequestLog::default();
            let site = start_mock_github_logged(
                MockReleaseSpec {
                    tag_name: "2.0.0",
                    assets: vec![(
                        "review-ide_2.0.0_all.deb",
                        5_000_000,
                        build(root, raw),
                        true,
                    )],
                },
                Some(log.clone()),
                false,
            )
            .await;
            let check = || {
                crate::services::updates_check::check_for_updates_inner(
                    &rt.state,
                    true,
                    DetailSources {
                        github_api_base: Some(&site.base),
                        forge: None,
                    },
                )
            };
            if i != 0 {
                let updates = check().await.unwrap().items;
                assert_eq!(updates.len(), 1, "new signed archive for {raw}");
            }
            let app = DEB_API
                .scope(
                    site.base.clone(),
                    s.scope(rt.installer().install_app_attempt(
                        req(if i == 0 {
                            InstallMode::Install
                        } else {
                            InstallMode::Update
                        }),
                        None,
                        Some((100 + i) as u64),
                    )),
                )
                .await
                .unwrap();
            assert_eq!(app.version, display);
            let proof = rt
                .state
                .db()
                .unwrap()
                .query_scalar_opt::<String, _>(
                    "SELECT receipt FROM installer_evidence WHERE app_id=?1",
                    [&app.app_id],
                )
                .unwrap()
                .unwrap();
            assert!(proof.starts_with(&format!("review-ide|all|{raw}|")));
            assert!(check().await.unwrap().items.is_empty());
            assert!(check().await.unwrap().items.is_empty());
            assert!(log.lock().unwrap().iter().any(|x| x == "→304"));
            assert!(rt.updates().get_cached_updates().unwrap().is_empty());
        }
    }
    #[tokio::test]
    async fn deployed_release_and_raw_package_version_remain_distinct_across_restarts() {
        let sandbox = DebSandbox::new().unwrap();
        let data = yezi_net::test_support::private_tempdir();
        let reqlog = RequestLog::default();
        let release = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0.0",
                assets: vec![(
                    "review-ide_2.0.0_all.deb",
                    5_000_000,
                    build(sandbox.root_path(), "1:1.5.0-2"),
                    true,
                )],
            },
            Some(reqlog.clone()),
            false,
        )
        .await;
        let rt = boot(data.path(), &sandbox).await;
        let a = DEB_API
            .scope(
                release.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(8),
                )),
            )
            .await
            .unwrap();
        assert_eq!(a.version, "1.5.0");
        assert_eq!(
            rt.state
                .db()
                .unwrap()
                .deployed_deb_release(&a)
                .unwrap()
                .as_deref(),
            Some("2.0.0")
        );
        // Both real desktop shells reach the same service. Override only the HTTP origin.
        for _ in 0..2 {
            let sources = DetailSources {
                github_api_base: Some(&release.base),
                forge: None,
            };
            assert!(crate::services::updates_check::check_for_updates_inner(
                &rt.state, true, sources
            )
            .await
            .unwrap()
            .items
            .is_empty());
        }
        assert!(reqlog.lock().unwrap().iter().any(|t| t == "→304"));
        assert_eq!(
            rt.state
                .db()
                .unwrap()
                .query_scalar_opt::<bool, _>(
                    "SELECT has_update FROM update_results WHERE app_id='acme/review-ide'",
                    []
                )
                .unwrap(),
            Some(false)
        );
        drop(rt);
        let rt = boot(data.path(), &sandbox).await;
        assert!(rt.updates().get_cached_updates().unwrap().is_empty());
        let offline = DetailSources {
            github_api_base: Some("offline://test"),
            forge: None,
        };
        assert!(
            crate::services::updates_check::check_for_updates_inner(&rt.state, false, offline)
                .await
                .unwrap()
                .items
                .is_empty()
        );
        // Same tag, same filename but a different verified build: do not suppress it.
        let next = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "2.0.0",
                assets: vec![(
                    "review-ide_2.0.0_all.deb",
                    5_000_000,
                    build(sandbox.root_path(), "1:1.5.0-3"),
                    true,
                )],
            },
            Some(reqlog.clone()),
            false,
        )
        .await;
        let src = DetailSources {
            github_api_base: Some(&next.base),
            forge: None,
        };
        let mut events = rt.state.events.subscribe();
        let rows = crate::services::updates_check::check_for_updates_inner(&rt.state, true, src)
            .await
            .unwrap()
            .items;
        assert_eq!(rows.len(), 1);
        let wire: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/deb_rebuild_update.json"
        ))
        .unwrap();
        let check_wire = |u: &yezi_model::models::UpdateItem| {
            assert_eq!(u.app_id, wire["app_id"].as_str().unwrap());
            assert_eq!(u.current_version, wire["current_version"].as_str().unwrap());
            assert_eq!(u.latest_version, wire["latest_version"].as_str().unwrap());
        };
        check_wire(&rows[0]);
        let mut emitted = 0;
        while let Ok(event) = events.try_recv() {
            if let yezi_net::events::CoreEvent::UpdateItemFound(item) = event {
                check_wire(&item);
                emitted += 1;
            }
        }
        assert_eq!(emitted, 1);
        let cached = rt.updates().get_cached_updates().unwrap();
        assert_eq!(cached.len(), 1);
        check_wire(&cached[0]);
    }
    #[tokio::test]
    async fn scanner_selects_same_executable_with_distinct_desktop_argv_across_upgrade_and_restart()
    {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let build = |version: &str| {
            let src = yezi_net::test_support::private_tempdir();
            fs::create_dir_all(src.path().join("DEBIAN")).unwrap();
            fs::create_dir_all(src.path().join("usr/bin")).unwrap();
            fs::create_dir_all(src.path().join("usr/share/applications")).unwrap();
            fs::write(
                src.path().join("DEBIAN/control"),
                format!(
                    "Package: multi-argv
Version: {version}
Architecture: all
Maintainer: Test <test@example.invalid>
Description: fixture
"
                ),
            )
            .unwrap();
            let binary = src.path().join("usr/bin/picked-editor");
            fs::write(
                &binary,
                r#"#!/bin/sh
printf %s "$1" > './argument.tmp' && /usr/bin/mv './argument.tmp' './argument.called'
"#,
            )
            .unwrap();
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
            for variant in ["plain", "review"] {
                let argv = if version == "3.0" {
                    format!("external-{variant}")
                } else {
                    variant.to_owned()
                };
                fs::write(
                    src.path()
                        .join("usr/share/applications")
                        .join(format!("{variant}.desktop")),
                    format!(
                        "[Desktop Entry]
Type=Application
Name=Review IDE
Exec=/usr/bin/picked-editor --{argv}
"
                    ),
                )
                .unwrap();
            }
            let archive = root.join(format!("fixtures-{version}.deb"));
            assert!(Command::new("/usr/bin/dpkg-deb")
                .arg("--build")
                .arg(src.path())
                .arg(&archive)
                .status()
                .unwrap()
                .success());
            fs::read(archive).unwrap()
        };
        let initial = start_mock_github(MockReleaseSpec {
            tag_name: "1.0",
            assets: vec![("multi-argv_1.0_all.deb", 5_000_000, build("1.0"), true)],
        })
        .await;
        let mut rt = boot(data.path(), &sandbox).await;
        let first = DEB_API
            .scope(
                initial.base,
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(1),
                )),
            )
            .await
            .unwrap_err();
        assert!(first.to_string().contains("入口待核对"), "{first}");
        let id = "acme/review-ide";
        let collect = |item: crate::scanner::AppMatchResult| {
            std::iter::once(item.primary_candidate())
                .chain(item.alternative_sources)
                .collect::<Vec<_>>()
        };
        let found = rt
            .scanner()
            .scan_and_match_local_apps()
            .await
            .unwrap()
            .into_iter()
            .find(|item| item.catalog_id == id)
            .expect("same path may have multiple valid launch choices");
        let choices = collect(found);
        assert_eq!(choices.len(), 2, "{choices:?}");
        assert_eq!(
            choices[0].resolved_executable_path,
            choices[1].resolved_executable_path
        );
        assert_ne!(choices[0].deb_entry_choice, choices[1].deb_entry_choice);
        let request = |candidate: &crate::scanner::MatchedSourceCandidate, key| {
            crate::scanner::ImportAppRequest {
                expected_link_target: None,
                deb_entry_choice: key,
                app_id: id.into(),
                app_name: "Review IDE".into(),
                version: "1.0".into(),
                install_path: candidate.resolved_executable_path.clone(),
                uninstall_command: None,
                installed_at: None,
                install_method: None,
                package_name: candidate.scanned.package_name.clone(),
            }
        };
        let review = choices
            .iter()
            .find(|c| c.scanned.display_name.ends_with("(review.desktop)"))
            .unwrap();
        for key in [None, Some("0".repeat(64))] {
            assert!(rt
                .scanner()
                .import_matched_apps(vec![request(review, key)])
                .await
                .is_err());
        }
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![request(review, review.deb_entry_choice.clone())])
                .await
                .unwrap(),
            1
        );
        drop(rt);
        rt = boot(data.path(), &sandbox).await;
        let marker = root.join("usr/bin/argument.called");
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"--review");
        fs::remove_file(&marker).unwrap();
        let new = start_mock_github(MockReleaseSpec {
            tag_name: "2.0",
            assets: vec![("multi-argv_2.0_all.deb", 5_000_000, build("2.0"), true)],
        })
        .await;
        let upgraded = DEB_API
            .scope(
                new.base,
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Update),
                    None,
                    Some(2),
                )),
            )
            .await
            .unwrap();
        assert_eq!(upgraded.version, "2.0");
        assert_eq!(
            rt.state
                .db()
                .unwrap()
                .deployed_deb_release(&upgraded)
                .unwrap()
                .as_deref(),
            Some("2.0")
        );
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"--review");
        fs::remove_file(&marker).unwrap();

        // Fail only selected read operations. Actual file ownership, package
        // database and SQLite survive; neither transient fault may hide the
        // row, offer another choice, or change its release binding on restart.
        drop(rt);
        rt = boot(data.path(), &sandbox).await;
        for (list, owner) in [(true, false), (false, true)] {
            sandbox.set_entry_read_fault(list, owner);
            let entries = rt.installer().get_installed_apps().await.unwrap();
            let visible = entries.iter().find(|app| app.app_id == id).unwrap();
            assert_eq!(visible.version, "2.0");
            assert_eq!(visible.asset_sha256, upgraded.asset_sha256);
            assert!(!rt
                .scanner()
                .scan_and_match_local_apps()
                .await
                .unwrap()
                .iter()
                .any(|item| item.catalog_id == id));
            // Package-manager read faults fall back to starting the recorded
            // executable directly without silently picking any desktop argv.
            assert!(rt.installer().launch_app(id).await.unwrap());
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                while !marker.exists() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            assert_eq!(fs::read(&marker).unwrap(), b"");
            fs::remove_file(&marker).unwrap();
        }
        sandbox.set_entry_read_fault(false, false);
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|app| app.app_id == id));
        // Leaving the executable unchanged cannot silently select other argv.
        fs::remove_file(root.join("usr/share/applications/review.desktop")).unwrap();
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"");
        fs::remove_file(&marker).unwrap();
        assert!(!rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|app| app.app_id == id));
        let still_valid = rt
            .scanner()
            .scan_and_match_local_apps()
            .await
            .unwrap()
            .into_iter()
            .find(|item| item.catalog_id == id)
            .expect("valid alternate choice still available");
        let only = still_valid.primary_candidate();
        assert!(only.scanned.display_name.ends_with("(plain.desktop)"));
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![request(&only, only.deb_entry_choice.clone())])
                .await
                .unwrap(),
            1
        );
        let row = rt
            .state
            .db()
            .unwrap()
            .get_installed_app(id)
            .unwrap()
            .unwrap();
        assert_eq!(row.asset_sha256, upgraded.asset_sha256);
        assert_eq!(
            rt.state
                .db()
                .unwrap()
                .deployed_deb_release(&row)
                .unwrap()
                .as_deref(),
            Some("2.0")
        );
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"--plain");
        fs::remove_file(&marker).unwrap();

        // Upgrade the same Deb package outside YeZi. Its program path remains
        // the same while the real desktop argv changes. No fallback execution,
        // archive witness or removal grant can cross that installation boundary.
        build("3.0");
        independent_dpkg(
            &sandbox,
            &["-i", "--", root.join("fixtures-3.0.deb").to_str().unwrap()],
        );
        drop(rt);
        rt = boot(data.path(), &sandbox).await;
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"");
        fs::remove_file(&marker).unwrap();
        let external = rt
            .scanner()
            .scan_and_match_local_apps()
            .await
            .unwrap()
            .into_iter()
            .find(|item| item.catalog_id == id)
            .expect("fresh choices from the current package");
        let choices = collect(external);
        assert_eq!(choices.len(), 2);
        let review = choices
            .iter()
            .find(|c| c.scanned.display_name.ends_with("(review.desktop)"))
            .unwrap();
        assert_eq!(
            review.scanned.package_name.as_deref(),
            Some("multi-argv:all")
        );
        assert_eq!(review.local_version, "3.0");
        assert!(!rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|app| app.app_id == id));
        for old in [None, only.deb_entry_choice.clone()] {
            assert!(rt
                .scanner()
                .import_matched_apps(vec![request(review, old)])
                .await
                .is_err());
        }
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![request(review, review.deb_entry_choice.clone())])
                .await
                .unwrap(),
            1
        );
        drop(rt);
        rt = boot(data.path(), &sandbox).await;
        let rows = rt.installer().get_installed_apps().await.unwrap();
        let selected = rows.iter().find(|row| row.app_id == id).unwrap();
        assert_eq!(selected.version, "3.0");
        assert!(selected.asset_name.is_empty());
        assert!(selected.asset_sha256.is_empty());
        assert!(selected.uninstall_command.is_none());
        {
            let db = rt.state.db().unwrap();
            assert!(db.deployed_deb_release(selected).unwrap().is_none());
            assert!(db.installation(id).unwrap().removal_grant.is_none());
        }
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"--external-review");
    }

    #[tokio::test]
    async fn scanner_entry_choice_resolves_two_clis_for_one_generation_without_new_removal_rights()
    {
        let sandbox = DebSandbox::new().unwrap();
        let root = sandbox.root_path();
        let data = yezi_net::test_support::private_tempdir();
        let src = yezi_net::test_support::private_tempdir();
        fs::create_dir_all(src.path().join("DEBIAN")).unwrap();
        fs::create_dir_all(src.path().join("usr/bin")).unwrap();
        fs::write(src.path().join("DEBIAN/control"),"Package: curated-utilities\nVersion: 1.0\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: Fixture CLIs\n").unwrap();
        for name in ["first-tool", "second-tool"] {
            let f = src.path().join("usr/bin").join(name);
            fs::write(
                &f,
                format!("#!/bin/sh\nprintf %s {name} > './{name}.tmp' && /usr/bin/mv './{name}.tmp' './{name}.called'\n"),
            )
            .unwrap();
            fs::set_permissions(f, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let deb = root.join("two.deb");
        assert!(Command::new("/usr/bin/dpkg-deb")
            .arg("--build")
            .arg(src.path())
            .arg(&deb)
            .status()
            .unwrap()
            .success());
        let site = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "1.0",
                assets: vec![(
                    "Release_1.0_all.deb",
                    5_000_000,
                    fs::read(deb).unwrap(),
                    true,
                )],
            },
            Some(RequestLog::default()),
            false,
        )
        .await;
        let rt = boot(data.path(), &sandbox).await;
        let fail = DEB_API
            .scope(
                site.base,
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(1),
                )),
            )
            .await
            .unwrap_err();
        assert!(fail.to_string().contains("入口待核对"), "{fail}");
        let id = "acme/review-ide";
        let found = rt
            .scanner()
            .scan_and_match_local_apps()
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.catalog_id == id)
            .unwrap();
        let paths = std::iter::once(found.primary_candidate())
            .chain(found.alternative_sources.clone())
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().all(
            |r| r.confidence_tier == crate::scanner::ConfidenceTier::Medium
                && r.scanned.package_name.as_deref() == Some("curated-utilities:all")
                && r.resolved_executable_path
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_absolute())
        ));
        let selection = |file: &str, pkg: &str| crate::scanner::ImportAppRequest {
            expected_link_target: None,
            deb_entry_choice: None,
            app_id: id.into(),
            app_name: "Review IDE".into(),
            version: String::new(),
            install_path: Some(root.join("usr/bin").join(file).display().to_string()),
            installed_at: None,
            uninstall_command: None,
            install_method: None,
            package_name: Some(pkg.into()),
        };
        // The actual package database already changed, but an arbitrary file or a
        // different package selected by mistake cannot finish the original operation.
        for bad in [
            selection("first-tool", "another-package"),
            selection("not-an-entry", "curated-utilities"),
        ] {
            assert!(rt.scanner().import_matched_apps(vec![bad]).await.is_err());
        }
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![selection("second-tool", "curated-utilities")])
                .await
                .unwrap(),
            1
        );
        drop(rt);
        let rt = boot(data.path(), &sandbox).await;
        let app = rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.app_id == id)
            .unwrap();
        let gen = rt.state.db().unwrap().installation_revision(id).unwrap();
        assert_eq!(app.install_method, "deb");
        assert!(app.install_path.ends_with("/second-tool"));
        assert!(app.asset_sha256.is_empty());
        assert_eq!(
            rt.state.db().unwrap().deployed_deb_release(&app).unwrap(),
            None
        );
        let receipt = || {
            rt.state
                .db()
                .unwrap()
                .query_scalar_opt::<String, _>(
                    "SELECT receipt FROM installer_evidence WHERE app_id=?1",
                    [id],
                )
                .unwrap()
                .unwrap()
        };
        assert!(receipt().ends_with("|unbound"));
        assert!(rt.installer().launch_app(id).await.unwrap());
        let marker = root.join("usr/bin/second-tool.called");
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(marker).unwrap(), b"second-tool");
        assert!(!root.join("usr/bin/first-tool.called").exists());
        assert!(!rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            rt.state.db().unwrap().installation_revision(id).unwrap(),
            gen
        );
        assert!(rt
            .scanner()
            .import_matched_apps(vec![selection("first-tool", "curated-utilities")])
            .await
            .is_err());
        assert!(receipt().ends_with("|unbound"));
        std::fs::rename(
            root.join("usr/bin/second-tool"),
            root.join("usr/bin/retired"),
        )
        .unwrap();
        assert!(rt.installer().launch_app(id).await.is_err());
        assert!(!root.join("usr/bin/first-tool.called").exists());
        assert!(!rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .iter()
            .any(|a| a.app_id == id));
        assert_eq!(
            rt.scanner()
                .import_matched_apps(vec![selection("first-tool", "curated-utilities")])
                .await
                .unwrap(),
            1
        );
        assert!(rt.installer().launch_app(id).await.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !root.join("usr/bin/first-tool.called").exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(receipt().ends_with("|unbound"));
    }
    #[tokio::test]
    async fn old_release_reply_after_two_real_upgrades_cannot_emit_or_cache_a_stale_update() {
        let sandbox = DebSandbox::new().unwrap();
        let data = yezi_net::test_support::private_tempdir();
        let rt = boot(data.path(), &sandbox).await;
        async fn update_site(root: &Path, tag: &str, version: &str) -> TestServer {
            let name = format!("review-ide_{tag}_all.deb");
            start_mock_github_logged(
                MockReleaseSpec {
                    tag_name: tag,
                    assets: vec![(&name, 5_000_000, build(root, version), true)],
                },
                Some(RequestLog::default()),
                false,
            )
            .await
        }
        let install = |base: String, mode, attempt| {
            let rt = rt.clone();
            let sandbox = sandbox.clone();
            async move {
                DEB_API
                    .scope(
                        base,
                        sandbox.scope(rt.installer().install_app_attempt(
                            req(mode),
                            None,
                            Some(attempt),
                        )),
                    )
                    .await
                    .unwrap()
            }
        };
        let first = update_site(sandbox.root_path(), "1.0", "1:1.5.0-1").await;
        install(first.base, InstallMode::Install, 1).await;
        let stale = update_site(sandbox.root_path(), "99.0", "1:1.5.0-99").await;
        // Hold the old reader *after* it has captured its installed snapshot and sent HTTP.
        // Use another runtime+SQLite connection as a real writer; no service locks or clocks
        // are mocked. No sleep determines ordering.
        let reader = boot(data.path(), &sandbox).await;
        let mut stream = reader.state.events.subscribe();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (resume, gate) = tokio::sync::oneshot::channel();
        let forward = tokio::spawn(async move {
            let mut pause = Some((entered, gate));
            while let Ok((mut socket, _)) = listener.accept().await {
                if let Some((entered, gate)) = pause.take() {
                    let _ = entered.send(());
                    if gate.await.is_err() {
                        break;
                    }
                }
                let target = stale.base.trim_start_matches("http://").to_owned();
                tokio::spawn(async move {
                    let mut server = tokio::net::TcpStream::connect(target).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut server).await;
                });
            }
        });
        let old = tokio::spawn(async move {
            let src = DetailSources {
                github_api_base: Some(&base),
                forge: None,
            };
            crate::services::updates_check::check_for_updates_inner(&reader.state, true, src).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(10), waiting)
            .await
            .expect("old HTTP arrived")
            .unwrap();
        let second = update_site(sandbox.root_path(), "2.0", "1:1.5.0-2").await;
        let third = update_site(sandbox.root_path(), "3.0", "1:1.5.0-3").await;
        let b = install(second.base, InstallMode::Update, 2).await;
        let c = install(third.base.clone(), InstallMode::Update, 3).await;
        assert_eq!(b.version, c.version); // both normalize to 1.5.0
        let current = DetailSources {
            github_api_base: Some(&third.base),
            forge: None,
        };
        assert!(
            crate::services::updates_check::check_for_updates_inner(&rt.state, true, current)
                .await
                .unwrap()
                .items
                .is_empty()
        );
        let row = || {
            rt.state
                .db()
                .unwrap()
                .query_scalar_opt::<String, _>(
                    "SELECT latest_version FROM update_results WHERE app_id='acme/review-ide'",
                    [],
                )
                .unwrap()
        };
        assert_eq!(row().as_deref(), Some("3.0"));
        resume.send(()).unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(10), old)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .items
                .is_empty()
        );
        while let Ok(event) = stream.try_recv() {
            assert!(
                !matches!(event, yezi_net::events::CoreEvent::UpdateItemFound(_)),
                "stale update reached the UI"
            );
        }
        assert_eq!(row().as_deref(), Some("3.0"));
        assert!(rt.updates().get_cached_updates().unwrap().is_empty());
        forward.abort();
    }
    #[tokio::test]
    async fn failed_receipt_commit_recovers_only_once_without_rerunning_dpkg() {
        let sandbox = DebSandbox::new().unwrap();
        let data = yezi_net::test_support::private_tempdir();
        let root = sandbox.root_path();
        let rt = boot(data.path(), &sandbox).await;
        let release = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "1.0",
                assets: vec![(
                    "review-ide_1.0_all.deb",
                    5_000_000,
                    build(root, "1.0"),
                    true,
                )],
            },
            None,
            false,
        )
        .await;
        let other = root.join("neighbor.deb");
        fs::write(
            &other,
            build_at(
                root,
                "1.0",
                "neighbor-desk",
                "neighbor-desk",
                "Neighbor Desk",
            ),
        )
        .unwrap();
        independent_dpkg(&sandbox, &["-i", "--", other.to_str().unwrap()]);
        rt.scanner()
            .import_matched_apps(vec![crate::scanner::ImportAppRequest {
                expected_link_target: None,
                deb_entry_choice: None,
                app_id: "studio/neighbor".into(),
                app_name: "Neighbor Desk".into(),
                version: "1.0".into(),
                install_path: Some(root.join("usr/sbin/neighbor-desk").display().to_string()),
                installed_at: Some(2),
                uninstall_command: None,
                install_method: None,
                package_name: None,
            }])
            .await
            .unwrap();
        rt.state.db().unwrap().exec_write("CREATE TRIGGER deny_test_receipt BEFORE INSERT ON installer_evidence WHEN NEW.app_id='acme/review-ide' BEGIN SELECT RAISE(ABORT,'simulated receipt failure'); END",[]).unwrap();
        let err = DEB_API
            .scope(
                release.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Install),
                    None,
                    Some(9),
                )),
            )
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("simulated receipt failure"),
            "{err}"
        );
        let visible = rt.installer().get_installed_apps().await.unwrap();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].app_id, "studio/neighbor");
        let logs = fs::read(root.join("var/log/dpkg.log")).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("usr/sbin/review-ide")).unwrap(),
            "1.0"
        );
        {
            let db = rt.state.db().unwrap();
            assert!(db.get_managed_record("acme/review-ide").unwrap().is_none());
            assert_eq!(db.deb_pending_intents().unwrap()[0].3, "deb_observed");
            assert!(db
                .record_exists("SELECT 1 FROM uninstall_history WHERE kind='operation'", [])
                .unwrap());
            db.exec_write("DROP TRIGGER deny_test_receipt", []).unwrap();
        }
        drop(rt);
        let mut rev = None;
        for _ in 0..2 {
            let rt = boot(data.path(), &sandbox).await;
            let apps = rt.installer().get_installed_apps().await.unwrap();
            assert!(apps
                .iter()
                .any(|a| a.app_id == "acme/review-ide" && a.version == "1.0"));
            {
                let db = rt.state.db().unwrap();
                let r = db.installation_revision("acme/review-ide").unwrap();
                assert_eq!(r, *rev.get_or_insert(r));
                assert!(db.deb_pending_intents().unwrap().is_empty());
                assert_eq!(
                    db.query_scalar_opt::<i64, _>(
                        "SELECT count(*) FROM installer_evidence WHERE app_id='acme/review-ide'",
                        []
                    )
                    .unwrap(),
                    Some(1)
                );
            }
            assert_eq!(fs::read(root.join("var/log/dpkg.log")).unwrap(), logs);
            let backup_path = data.path().join("backup.json");
            rt.social().export_backup_to(&backup_path).await.unwrap();
            let raw = fs::read_to_string(backup_path).unwrap();
            assert!(
                !raw.contains("lifecycle_operations")
                    && !raw.contains("installer_evidence")
                    && !raw.contains("receipt_bindings")
            );
            let proof = rt
                .state
                .db()
                .unwrap()
                .query_scalar_opt::<String, _>(
                    "SELECT receipt FROM installer_evidence WHERE app_id='acme/review-ide'",
                    [],
                )
                .unwrap()
                .unwrap();
            assert!(!raw.contains(&proof));
        }
    }
    #[tokio::test]
    async fn install_restart_update_and_remove_using_real_package_database() {
        let sandbox = DebSandbox::new().unwrap();
        // Keep application data beside, not inside, the package root.
        let data = yezi_net::test_support::private_tempdir();
        let root = sandbox.root_path();
        let binary = root.join("usr/sbin/review-ide");
        let log = RequestLog::default();
        for (version, mode) in [
            ("1.0.0", InstallMode::Install),
            ("2.0.0", InstallMode::Update),
            ("2.0.1", InstallMode::Update),
        ] {
            let asset_name = format!("WezTerm-{version}-Ubuntu22.04.deb");
            let bytes = build(root, version);
            let mut assets = vec![(asset_name.as_str(), 5_000_000, bytes.clone(), true)];
            if mode == InstallMode::Update {
                assets.insert(
                    0,
                    ("WezTerm-2.0-Debian12.deb", 5_000_000, bytes.clone(), true),
                );
                assets.push(("WezTerm-canary-2.0-Ubuntu22.04.deb", 5_000_000, bytes, true));
            }
            if version == "2.0.1" {
                assets.reverse();
            }
            let release = start_mock_github_logged(
                MockReleaseSpec {
                    tag_name: version,
                    assets,
                },
                Some(log.clone()),
                false,
            )
            .await;
            let rt = boot(data.path(), &sandbox).await;
            if mode == InstallMode::Update {
                let found = sandbox
                    .scope(rt.installer().get_installed_apps())
                    .await
                    .unwrap();
                assert!(found.iter().any(|a| a.app_id == "acme/review-ide"
                    && a.version == if version == "2.0.0" { "1.0.0" } else { "2.0.0" }));
            }
            DEB_API
                .scope(
                    release.base.clone(),
                    sandbox.scope(async {
                        let app = rt
                            .installer()
                            .install_app_attempt(req(mode), None, Some(100))
                            .await
                            .unwrap();
                        assert_eq!(app.version, version);
                        assert_eq!(Path::new(&app.install_path), binary);
                        assert_eq!(fs::read_to_string(&binary).unwrap(), version);
                        // Explicit reinstall exercises conditional GETs with the same live Release.
                        rt.installer()
                            .install_app_attempt(req(mode), None, Some(101))
                            .await
                            .unwrap();
                    }),
                )
                .await;
        }
        let bad = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: "3.0",
                assets: vec![(
                    "review-ide_3.0_all.deb",
                    5_000_000,
                    build(root, "3.0"),
                    true,
                )],
            },
            Some(log.clone()),
            true,
        )
        .await;
        let before = fs::read(root.join("var/log/dpkg.log")).unwrap();
        let rt = boot(data.path(), &sandbox).await;
        assert!(DEB_API
            .scope(
                bad.base.clone(),
                sandbox.scope(rt.installer().install_app_attempt(
                    req(InstallMode::Update),
                    None,
                    Some(102)
                ))
            )
            .await
            .is_err());
        assert_eq!(before, fs::read(root.join("var/log/dpkg.log")).unwrap());
        assert_eq!(fs::read_to_string(&binary).unwrap(), "2.0.1");
        drop(rt);
        let log = log.lock().unwrap().clone();
        assert!(log.iter().any(|s| s == "→304"));
        assert!(log.iter().any(|s| s.contains("/dl/SHA256SUMS")));
        assert!(log
            .iter()
            .any(|s| s.contains("/dl/WezTerm-2.0.0-Ubuntu22.04.deb")));
        assert!(log
            .iter()
            .any(|s| s.to_ascii_lowercase().contains("if-none-match:")));
        assert!(!log
            .iter()
            .any(|r| r.lines().next().is_some_and(|s| s.contains("GET /dl/")
                && (s.to_ascii_lowercase().contains("debian12") || s.contains("canary")))));
        let rt = boot(data.path(), &sandbox).await;
        sandbox
            .scope(async {
                use crate::services::UninstallOutcome;
                let UninstallOutcome::Confirm { token, .. } = rt
                    .installer()
                    .uninstall_reviewed("acme/review-ide", None, false)
                    .await
                    .unwrap()
                else {
                    panic!("expected removal review");
                };
                assert!(matches!(
                    rt.installer()
                        .uninstall_reviewed("acme/review-ide", Some(token), false)
                        .await
                        .unwrap(),
                    UninstallOutcome::Done { .. }
                ));
                assert!(!binary.exists());
                assert!(rt
                    .state
                    .db()
                    .unwrap()
                    .get_installed_app("acme/review-ide")
                    .unwrap()
                    .is_none());
            })
            .await;
    }
}

#[tokio::test]
async fn host_capability_prevents_an_unusable_download_and_tracks_refresh() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, downloads, _) = setup_state(tmp.path());
    let name = "demo_1.0_amd64.deb";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0",
        assets: vec![(name, 5_000_000, vec![1, 2, 3, 4], true)],
    })
    .await;
    let mut source = SourcesHost {
        state: &state,
        system_tools: false,
        sources: DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
    };
    let target = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    let id = "acme/demo";
    let mut detail = source.resolve_detail(id, false).await.unwrap();
    source.install_environment().project(&mut detail, target);
    let disabled = detail
        .releases
        .iter()
        .find(|a| a.name == name)
        .unwrap()
        .actions
        .unwrap();
    assert!(!disabled.install.can_attempt());
    assert!(disabled.download.can_attempt());
    let result = crate::installer::download::select_download_asset_with_plan(
        &source,
        id,
        InstallMode::Install,
        &InstalledLayout::None,
        Some(name),
        target,
    )
    .await;
    assert!(result.unwrap_err().contains("missing_package_tool"));
    assert_eq!(std::fs::read_dir(&downloads).unwrap().count(), 0);
    source.system_tools = true;
    source.install_environment().project(&mut detail, target);
    assert!(detail
        .releases
        .iter()
        .find(|a| a.name == name)
        .unwrap()
        .actions
        .unwrap()
        .install
        .can_attempt());
    let (_, asset) = crate::installer::download::select_download_asset_with_plan(
        &source,
        id,
        InstallMode::Install,
        &InstalledLayout::None,
        Some(name),
        target,
    )
    .await
    .unwrap();
    assert_eq!(asset.name, name);
}

#[tokio::test]
async fn host_capability_blocks_cross_platform_install_but_not_explicit_download() {
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let name = "demo-win64-setup.exe";
    let bytes = synthetic_pe(2, b"not executed");
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0",
        assets: vec![(name, 5_000_000, bytes.clone(), true)],
    })
    .await;
    let source = SourcesHost {
        state: &state,
        system_tools: false,
        sources: DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        },
    };
    let target = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    let id = "acme/demo";
    let mut details = source.resolve_detail(id, false).await.unwrap();
    source.install_environment().project(&mut details, target);
    let projected = details
        .releases
        .iter()
        .find(|a| a.name == name)
        .unwrap()
        .actions
        .unwrap();
    assert_eq!(
        projected.install,
        crate::models::ActionAvailability::WrongPlatform
    );
    assert_eq!(
        projected.download,
        crate::models::ActionAvailability::Available
    );
    let error = crate::installer::download::select_download_asset_with_plan(
        &source,
        id,
        InstallMode::Install,
        &InstalledLayout::None,
        Some(name),
        target,
    )
    .await
    .unwrap_err();
    assert!(error.contains("wrong_platform"));
    assert!(!srv
        .requests()
        .iter()
        .any(|r| r.contains(&format!("/dl/{name}"))));
    let events = yezi_net::events::EventHub::new(16);
    let downloaded = crate::installer::download::download_only(&events, &source, id, Some(name))
        .await
        .unwrap();
    assert_eq!(downloaded.file_name, "acmedemo_demo-win64-setup.exe");
    assert_eq!(std::fs::read(downloaded.file_path).unwrap(), bytes);
    assert!(state.db().unwrap().get_installed_app(id).unwrap().is_none());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn visible_card_batch_uses_only_fresh_public_rows_and_current_machine_facts() {
    use crate::models::ActionAvailability;
    use crate::services::installer_query::cached_card_actions;
    let tmp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(tmp.path());
    let state = Arc::new(state);
    let id = "acme/demo";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "1.0",
        assets: vec![("demo-win64-setup.exe", 5_000_000, vec![0; 128], true)],
    })
    .await;
    let mut detail = {
        let source = SourcesHost {
            state: &state,
            system_tools: false,
            sources: DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
        };
        source.resolve_detail(id, false).await.unwrap()
    };
    drop(srv);
    let asset = detail.releases.first_mut().unwrap();
    asset.os = "windows".into();
    asset.kind = "setup_exe".into();
    asset.arch = "x86_64".into();
    // Never trust action flags persisted by a previous machine.
    asset.actions = Some(crate::models::ReleaseActions {
        observed_package_choice: None,
        default_selected: None,
        install: ActionAvailability::Available,
        download: ActionAvailability::Available,
        update: ActionAvailability::Available,
        uninstall: ActionAvailability::Available,
    });
    detail.releases.truncate(1);
    {
        let db = state.db().unwrap();
        db.set_setting("detail_cache_ttl_minutes", "60").unwrap();
        db.save_app_detail(id, &detail).unwrap();
        let mut private = detail.clone();
        private.is_private = true;
        db.save_app_detail("acme/private", &private).unwrap();
    }
    let rows = cached_card_actions(
        state.clone(),
        vec![id.into(), "acme/private".into(), "acme/uncached".into()],
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows.get(id), Some(&ActionAvailability::WrongPlatform));
    let a = &mut detail.releases[0];
    a.name = "demo-x86_64.AppImage".into();
    a.os = "linux".into();
    a.kind = "appimage".into();
    state.db().unwrap().save_app_detail(id, &detail).unwrap();
    assert!(cached_card_actions(state.clone(), vec![id.into()])
        .await
        .unwrap()[id]
        .can_attempt());
    state
        .db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "0")
        .unwrap();
    assert!(cached_card_actions(state.clone(), vec![id.into()])
        .await
        .unwrap()
        .is_empty());
    assert!(cached_card_actions(state, vec![id.into(); 129])
        .await
        .is_err());
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires real RPM and rpmbuild in scripts/test-isolated-rpm-lifecycle.sh"]
async fn isolated_rpm_engine_records_owned_cli_across_two_real_updates() {
    PRIVATE_RPM_TRANSACTIONS
        .scope(true, isolated_rpm_writes())
        .await;
}
#[cfg(target_os = "linux")]
async fn isolated_rpm_writes() {
    use crate::installer::{engine::ExternalEvidenceReader, platform::linux::rpm_fixture::Probe};
    static LAUNCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static FIX: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();
    fn fixture() -> Probe<'static> {
        let (root, executable) = FIX.get().unwrap();
        Probe { root, executable }
    }
    let scratch = PathBuf::from(std::env::var_os("YEZI_RPM_TEST_SCRATCH").unwrap())
        .canonicalize()
        .unwrap();
    assert!(scratch.starts_with(std::env::temp_dir()));
    FIX.set((scratch.join("core-root"), scratch.join("query")))
        .unwrap();
    let fixture_state = yezi_net::test_support::private_tempdir();
    let mut env = EngineEnv::from(TargetHost::current());
    env.external_evidence = ExternalEvidenceReader {
        #[cfg(target_os = "linux")]
        rpm_inventory: |expected| fixture().inventory(expected),
        installer: |path, kind| {
            (*kind == AssetKind::Rpm)
                .then(|| fixture().archive(path))
                .flatten()
        },
        candidates: |expected| fixture().candidates(expected),
        program: |p| fixture().owner(p),
        located: |_, _| None,
        version: |_| None,
    };
    env.run_external_installer = |sealed, kind, _| {
        Box::pin(async move {
            assert_eq!(kind, &AssetKind::Rpm);
            LAUNCHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let probe = fixture();
            let copy = tempfile::NamedTempFile::new_in(probe.root.parent().unwrap())?;
            std::fs::copy(sealed, copy.path())?;
            let flag = probe.install_flag(copy.path())?;
            let result = std::process::Command::new(probe.executable)
                .args([flag, "--"])
                .arg(copy.path())
                .output()?;
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            Ok(())
        })
    };
    let id = "owner/yezi-048-cli";
    for (v, name) in [
        ("1.0.0", "yezi-048-cli-1.0.0-linux-x86_64.rpm"),
        ("2.0.0", "yezi-048-cli-2.0.0-linux-x86_64.rpm"),
        ("3.0.0", "yezi-048-cli-3.0.0-linux-x86_64.rpm"),
    ] {
        let package = std::fs::read(scratch.join(name)).unwrap();
        let calls = RequestLog::default();
        let srv = start_mock_github_logged(
            MockReleaseSpec {
                tag_name: v,
                assets: vec![(name, package.len() as u64, package, true)],
            },
            Some(calls.clone()),
            false,
        )
        .await;
        let (state, _, _) = setup_state(fixture_state.path());
        crate::repositories::detail_service::resolve_app_detail(
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            id,
            true,
        )
        .await
        .unwrap();
        if v == "2.0.0" {
            let before = calls.lock().unwrap().len();
            let denied = PRIVATE_RPM_TRANSACTIONS
                .scope(
                    false,
                    install_or_update_with_sources(
                        None,
                        &state,
                        DetailSources {
                            github_api_base: Some(&srv.base),
                            forge: None,
                        },
                        InstallRequest {
                            app_id: id.into(),
                            mode: InstallMode::Install,
                            asset_name: Some(name.into()),
                            ..Default::default()
                        },
                        env,
                    ),
                )
                .await
                .unwrap_err();
            assert!(denied.to_string().contains("系统包管理器更新"));
            assert_eq!(
                calls.lock().unwrap().len(),
                before,
                "no release/asset request for blocked system update"
            );
            assert_eq!(LAUNCHES.load(std::sync::atomic::Ordering::SeqCst), 1);
        }
        let result = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            InstallRequest {
                app_id: id.to_owned(),
                asset_name: Some(name.into()),
                ..Default::default()
            },
            env,
        )
        .await
        .unwrap_or_else(|e| {
            panic!(
                "native RPM {v}: {e:?}; history {:?}; launch count {:?}",
                state.db().unwrap().uninstall_history().unwrap(),
                LAUNCHES.load(std::sync::atomic::Ordering::SeqCst)
            )
        });
        let expected = fixture().root.join("opt/yezi-048-cli/bin/yezi-048-cli");
        assert_eq!(Path::new(&result.install_path), expected);
        let out = std::process::Command::new(&expected).output().unwrap();
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            if v == "3.0.0" { "2.0.0" } else { v }
        );
        drop(state);
        let (opened, _, _) = setup_state(fixture_state.path());
        assert_eq!(
            opened
                .db()
                .unwrap()
                .get_installed_app(id)
                .unwrap()
                .unwrap()
                .version,
            if v == "3.0.0" { "2.0.0" } else { v }
        );
        let history = opened.db().unwrap().uninstall_history().unwrap();
        assert!(history
            .iter()
            .filter_map(|v| serde_json::from_str::<serde_json::Value>(v).ok())
            .any(|r| r["status"] == "completed"
                && r["version"] == v
                && r["fresh_before"]["expected"]["native_stamp"].as_str()
                    == Some(match v {
                        "1.0.0" => "1:1.0.0-2",
                        "2.0.0" => "1:2.0.0-2",
                        _ => "1:2.0.0-3",
                    })));
        if v == "3.0.0" {
            // Exercise the real shared update service, replacing only the rpmdb
            // lookup with its private-root equivalent. No subprocess is launched by a refresh.
            let current = DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            };
            for _ in 0..2 {
                assert!(
                    crate::services::updates_check::check_inventory_with_evidence(
                        &opened,
                        true,
                        current,
                        env.external_evidence
                    )
                    .await
                    .unwrap()
                    .items
                    .is_empty()
                );
            }
            assert!(calls.lock().unwrap().iter().any(|s| s == "→304"));
            let different =
                std::fs::read(scratch.join("yezi-048-cli-1.0.0-linux-x86_64.rpm")).unwrap();
            let replacement = start_mock_github(MockReleaseSpec {
                tag_name: v,
                assets: vec![(name, different.len() as u64, different, true)],
            })
            .await;
            let sources = DetailSources {
                github_api_base: Some(&replacement.base),
                forge: None,
            };
            let rebuilt = crate::services::updates_check::check_inventory_with_evidence(
                &opened,
                true,
                sources,
                env.external_evidence,
            )
            .await
            .unwrap()
            .items;
            assert_eq!(rebuilt.len(), 1);
            assert_eq!(rebuilt[0].latest_version, "3.0.0");
        }
    }
    let package = std::fs::read(scratch.join("wrong.rpm")).unwrap();
    let name = "yezi-048-cli-4.0.0-linux-x86_64.rpm";
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "4.0.0",
        assets: vec![(name, package.len() as u64, package, true)],
    })
    .await;
    let (state, _, _) = setup_state(fixture_state.path());
    let source = DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    crate::repositories::detail_service::resolve_app_detail(&state, source, id, true)
        .await
        .unwrap();
    let newer = crate::services::updates_check::check_inventory_with_evidence(
        &state,
        true,
        source,
        env.external_evidence,
    )
    .await
    .unwrap()
    .items;
    assert_eq!(newer.len(), 1);
    assert_eq!(newer[0].latest_version, "4.0.0");
    let error = install_or_update_with_sources(
        None,
        &state,
        source,
        InstallRequest {
            app_id: id.to_owned(),
            asset_name: Some(name.into()),
            ..Default::default()
        },
        env,
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("身份无法匹配"), "{error}");
    assert_eq!(LAUNCHES.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_installed_app(id)
            .unwrap()
            .unwrap()
            .version,
        "2.0.0"
    );
    assert!(!std::process::Command::new(fixture().executable)
        .args(["-q", "--", "yezi-048-other"])
        .output()
        .unwrap()
        .status
        .success());
    // Simulate a legitimate external replacement in the **private** rpmdb. The
    // old SQLite receipt cannot suppress the already known upstream release.
    let tool = fixture().executable;
    let same = scratch.join("yezi-048-cli-3.0.0-linux-x86_64.rpm");
    let entry = fixture().root.join("opt/yezi-048-cli/bin/yezi-048-cli");
    let old = fixture().owner(&entry).unwrap();
    assert!(std::process::Command::new(tool)
        .args(["-U", "--replacepkgs", "--"])
        .arg(&same)
        .status()
        .unwrap()
        .success());
    let new = fixture().owner(&entry).unwrap();
    assert_eq!(old.native_stamp, new.native_stamp);
    assert_ne!(old.rpm_instance, new.rpm_instance);
    let installed = state.db().unwrap().get_installed_app(id).unwrap().unwrap();
    let receipt =
        crate::installer::rpm_deployment::RpmReleaseProof::load(&state.db().unwrap(), &installed)
            .unwrap()
            .unwrap();
    assert!(receipt.confirmed_release(env.external_evidence).is_none());
    let original_generation = state.db().unwrap().installation(id).unwrap().generation;
    let visible = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    let replaced = visible.iter().find(|r| r.app_id == id).unwrap();
    assert!(replaced.asset_sha256.is_empty());
    assert_eq!(replaced.version, "2.0.0");
    let after_reinstall = state.db().unwrap().installation(id).unwrap();
    assert!(after_reinstall.generation > original_generation);
    let visible = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    assert!(visible.iter().any(|r| r.app_id == id));
    assert_eq!(
        state.db().unwrap().installation(id).unwrap().generation,
        after_reinstall.generation
    );
    let previous = scratch.join("yezi-048-cli-1.0.0-linux-x86_64.rpm");
    assert!(std::process::Command::new(tool)
        .args(["-e", "--", "yezi-048-cli.x86_64"])
        .status()
        .unwrap()
        .success());
    assert!(std::process::Command::new(tool)
        .args(["-U", "--"])
        .arg(previous)
        .status()
        .unwrap()
        .success());
    let name = "yezi-048-cli-3.0.0-linux-x86_64.rpm";
    let bytes = std::fs::read(scratch.join(name)).unwrap();
    let original = start_mock_github(MockReleaseSpec {
        tag_name: "3.0.0",
        assets: vec![(name, bytes.len() as u64, bytes, true)],
    })
    .await;
    let src = DetailSources {
        github_api_base: Some(&original.base),
        forge: None,
    };
    let rows = crate::services::updates_check::check_inventory_with_evidence(
        &state,
        true,
        src,
        env.external_evidence,
    )
    .await
    .unwrap()
    .items;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].latest_version, "3.0.0");
    let installed = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    assert_eq!(
        installed.iter().find(|r| r.app_id == id).unwrap().version,
        "1.0.0"
    );
    let lower_generation = state.db().unwrap().installation(id).unwrap().generation;
    // An ordinary external rpm upgrade, never a privileged YeZi transaction.
    assert!(std::process::Command::new(tool)
        .args(["-U", "--"])
        .arg(same)
        .status()
        .unwrap()
        .success());
    drop(state);
    let (state, _, _) = setup_state(fixture_state.path());
    let installed = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    assert_eq!(
        installed.iter().find(|r| r.app_id == id).unwrap().version,
        "2.0.0"
    );
    let latest = state.db().unwrap().installation(id).unwrap();
    assert!(latest.generation > lower_generation);
    if std::env::var_os("YEZI_RPM_COEXIST_DEB").is_some() {
        use crate::models::ActionAvailability::*;
        let deb_db = fixture().root.join("var/lib/dpkg");
        let deb_entry = fixture().root.join("opt/yezi-048-deb/bin/yezi-048-deb");
        for (deb, rpm) in [(true, true), (false, true), (true, false)] {
            assert_eq!(
                fixture().routed_owner(&entry, deb.then_some(deb_db.as_path()), rpm),
                rpm.then_some(Some(AssetKind::Rpm))
            );
            assert_eq!(
                fixture().routed_owner(&deb_entry, deb.then_some(deb_db.as_path()), rpm),
                deb.then_some(Some(AssetKind::Deb))
            );
            let tools = crate::installer::capabilities::InstallEnvironment {
                deb_tools: deb,
                rpm_tool: rpm,
                pkexec: true,
                ..Default::default()
            };
            for (name, available) in [("app-x86_64.rpm", rpm), ("app_1.0_amd64.deb", deb)] {
                let (kind, os, arch) = yezi_assets::classify_asset_fields(name);
                let detail:crate::models::ReleaseAsset=serde_json::from_value(serde_json::json!({
                    "name":name,"download_url":"https://example.invalid/asset","size_bytes":2_000_000,
                    "kind":kind,"os":os,"arch":arch,"recommended":false
                })).unwrap();
                let actions = tools.actions(&detail, TargetHost::current());
                assert_eq!(
                    actions.install,
                    if available {
                        RequiresInspection
                    } else {
                        MissingPackageTool
                    }
                );
                assert_eq!(actions.download, Available);
                if name.ends_with(".deb") && deb {
                    assert_eq!(actions.uninstall, MissingRemovalHelper);
                }
            }
        }
        assert!(deb_entry.is_file());
    }
    let state = std::sync::Arc::new(state);
    // Actual surviving package with the executable moved to a non-launchable
    // location; this must not be conflated with an absent rpmdb instance.
    assert!(std::process::Command::new(tool)
        .args(["-U", "--"])
        .arg(scratch.join("no-entry.rpm"))
        .status()
        .unwrap()
        .success());
    let rows = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    let current = rows.iter().find(|r| r.app_id == id).unwrap();
    assert_eq!(current.version, "4.0.0");
    assert!(current.install_path.is_empty());
    assert!(state.db().unwrap().installation(id).unwrap().generation > latest.generation);
    assert!(
        crate::services::installer_query::launch_app(state.clone(), id.into())
            .await
            .unwrap_err()
            .to_string()
            .contains("程序入口")
    );
    let latest = state.db().unwrap().installation(id).unwrap();
    let refusal = crate::installer::InstallEngine::uninstall(state.as_ref(), id)
        .await
        .unwrap_err();
    assert!(
        refusal.to_string().contains("RPM") && refusal.to_string().contains("系统软件包管理器"),
        "{refusal}"
    );
    assert!(!entry.exists());
    assert!(fixture()
        .root
        .join("opt/yezi-048-cli/private/yezi-048-cli")
        .is_file());
    assert!(std::process::Command::new(tool)
        .args(["-e", "--", "yezi-048-cli.x86_64"])
        .status()
        .unwrap()
        .success());
    // The same path is now owned by a different real RPM, not the original tool.
    assert!(std::process::Command::new(tool)
        .args(["-i", "--"])
        .arg(scratch.join("wrong.rpm"))
        .status()
        .unwrap()
        .success());
    assert_eq!(
        fixture().owner(&entry).unwrap().identity.product,
        "yezi-048-other.x86_64"
    );
    let rows = crate::services::installer_query::get_installed_apps_with_external_evidence(
        &state,
        env.external_evidence,
    )
    .await
    .unwrap();
    assert!(!rows.iter().any(|r| r.app_id == id));
    let before_launch = std::fs::metadata(&entry).unwrap().permissions();
    let error = crate::services::installer_query::launch_app(state.clone(), id.into())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("入口"));
    assert_eq!(
        std::fs::metadata(&entry).unwrap().permissions(),
        before_launch
    );
    let imported_id = "owner/rpm-import";
    let request = crate::scanner::ImportAppRequest {
        app_id: imported_id.into(),
        app_name: "Imported RPM".into(),
        version: "untrusted".into(),
        install_path: Some(entry.to_str().unwrap().into()),
        uninstall_command: None,
        installed_at: None,
        install_method: None,
        package_name: None,
        expected_link_target: None,
        deb_entry_choice: None,
    };
    let imported = crate::services::scanner::import_matched_apps_impl(
        state.clone(),
        vec![request],
        false,
        env.external_evidence,
        |path| {
            fixture().routed_owner(
                Path::new(path),
                std::env::var_os("YEZI_RPM_COEXIST_DEB")
                    .map(|_| fixture().root.join("var/lib/dpkg"))
                    .as_deref(),
                true,
            )
        },
    )
    .await
    .unwrap();
    assert_eq!(imported, 1);
    let row = state
        .db()
        .unwrap()
        .get_installed_app(imported_id)
        .unwrap()
        .unwrap();
    assert_eq!(row.install_method, "rpm");
    assert_eq!(row.version, "2.0.0");
    assert!(row.asset_sha256.is_empty());
    assert!(
        crate::installer::InstallEngine::uninstall(&*state, imported_id)
            .await
            .unwrap_err()
            .to_string()
            .contains("RPM")
    );
    assert!(fixture().owner(&entry).is_some());
    let db = state.db().unwrap();
    assert!(db.get_managed_record(id).unwrap().is_some());
    assert!(db.get_cached_update_version(id).unwrap().is_none());
    assert!(db.installation(id).unwrap().preview_epoch > latest.preview_epoch);
    assert_eq!(
        std::fs::read(&entry).unwrap().get(..4),
        Some(b"\x7fELF".as_slice())
    );
    assert_eq!(LAUNCHES.load(std::sync::atomic::Ordering::SeqCst), 3);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn portable_releases_survive_two_reopens_db_failure_and_stale_consent_on_elf_and_pe() {
    for (target, platform, member) in [
        (TargetHost::current(), "linux-x86_64", "tool"),
        (win_host(), "windows-x86_64", "tool.exe"),
    ] {
        exercise_reopened_portable_releases(target, platform, member, None).await;
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
#[ignore = "scripts/test-macos-portable-linux-fixture.py supplies three distinct linked releases"]
async fn linked_macos_releases_reopen_update_recover_and_preserve_their_neighbors() {
    let dir = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_MACHO_RELEASES").unwrap());
    exercise_reopened_portable_releases(
        TargetHost::new(DetectedOs::MacOS, DetectedArch::X86_64),
        "macos-x86_64",
        "tool",
        Some(&dir),
    )
    .await;
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
async fn exercise_reopened_portable_releases(
    target: TargetHost,
    platform: &str,
    member: &str,
    linked: Option<&Path>,
) {
    use crate::services::{preview_action, uninstall_reviewed, LifecycleAction, UninstallOutcome};
    use std::{fs, process::Command};
    const ID: &str = "acme/tool";
    let tmp = yezi_net::test_support::private_tempdir();
    let shared = tmp.path().join("工具 bin");
    fs::create_dir(&shared).unwrap();
    let path = shared.join(member);
    let neighbor = shared.join("settings.json");
    fs::write(&neighbor, b"user preferences").unwrap();
    let mut previous = Vec::new();
    let mut outdated = None;
    for version in ["1.0.0", "2.0.0", "3.0.0"] {
        let program = if let Some(dir) = linked {
            fs::read(dir.join(version).join("tool-x86_64")).unwrap()
        } else if target.os == DetectedOs::Linux {
            let src = tmp.path().join("version.c");
            let out = tmp.path().join("fixture");
            fs::write(
                &src,
                format!("#include <stdio.h>\nint main(void){{puts(\"{version}\");return 0;}}"),
            )
            .unwrap();
            assert!(Command::new("cc")
                .arg(&src)
                .arg("-o")
                .arg(&out)
                .status()
                .unwrap()
                .success());
            fs::read(out).unwrap()
        } else {
            synthetic_pe(3, version.as_bytes())
        };
        let archive = make_zip_bytes(&[(member, &program), ("README.md", b"release notes")]);
        let name = format!("tool-{version}-{platform}.zip");
        let srv = start_mock_github(MockReleaseSpec {
            tag_name: version,
            assets: vec![(&name, 2_000_000, archive, true)],
        })
        .await;
        let sources = DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        };
        let (state, _, _) = setup_state(tmp.path());
        let fresh = previous.is_empty();
        let request = InstallRequest {
            app_id: ID.into(),
            mode: if fresh {
                InstallMode::Install
            } else {
                InstallMode::Update
            },
            custom_install_dir: fresh.then(|| shared.to_string_lossy().into_owned()),
            placement: if fresh {
                InstallPlacement::Shared
            } else {
                InstallPlacement::Portable
            },
            ..Default::default()
        };
        if version == "2.0.0" {
            if target == TargetHost::current() {
                use std::os::unix::fs::PermissionsExt;
                let mode = shared.metadata().unwrap().permissions();
                fs::set_permissions(&shared, fs::Permissions::from_mode(0o500)).unwrap();
                // Privileged runners can write despite the mode; the product
                // should reflect effective permissions, not assume rw bits.
                let probe = shared.join("root-only-permission-probe");
                if fs::write(&probe, b"fixture").is_err() {
                    let denied = install_or_update_with_sources(
                        None,
                        &state,
                        sources,
                        request.clone(),
                        target,
                    )
                    .await
                    .unwrap_err();
                    assert!(denied.to_string().contains("没有写入"), "{denied}");
                    assert_eq!(
                        shared.metadata().unwrap().permissions().mode() & 0o777,
                        0o500
                    );
                    assert_eq!(fs::read(&path).unwrap(), previous);
                    assert_eq!(fs::read(&neighbor).unwrap(), b"user preferences");
                    assert_eq!(registry_state(&state, ID), Some(DownloadState::Error));
                    assert_eq!(
                        state
                            .db()
                            .unwrap()
                            .get_managed_record(ID)
                            .unwrap()
                            .unwrap()
                            .version,
                        "1.0.0"
                    );
                } else {
                    fs::remove_file(probe).unwrap();
                }
                fs::set_permissions(&shared, mode).unwrap();
            }

            state.db().unwrap().conn().execute_batch("CREATE TEMP TRIGGER stop_fixture BEFORE UPDATE ON installed_apps BEGIN SELECT RAISE(ABORT,'fixture ledger unavailable'); END;").unwrap();
            let err =
                install_or_update_with_sources(None, &state, sources, request.clone(), target)
                    .await
                    .unwrap_err();
            assert!(
                err.to_string().contains("fixture ledger unavailable"),
                "{err}"
            );
            assert_eq!(fs::read(&path).unwrap(), previous);
            assert_eq!(fs::read(&neighbor).unwrap(), b"user preferences");
            drop(state);
            // New connection: no fault injection, rolls back on exactly the old generation.
            let (check, _, _) = setup_state(tmp.path());
            let check = Arc::new(check);
            let apps = crate::services::get_installed_apps(&check).await.unwrap();
            assert!(apps.iter().any(|a| a.app_id == ID
                && a.version == "1.0.0"
                && Path::new(&a.install_path) == path));
            drop(check);
        }
        let (state, _, _) = setup_state(tmp.path());
        let installed = install_or_update_with_sources(None, &state, sources, request, target)
            .await
            .unwrap();
        assert_eq!(installed.version, version);
        assert_eq!(Path::new(&installed.install_path), path);
        assert_eq!(fs::read(&path).unwrap(), program);
        if target.os == DetectedOs::Linux {
            let ran = Command::new(&path)
                .arg("--version")
                .current_dir(&shared)
                .output()
                .unwrap();
            assert!(ran.status.success());
            assert_eq!(std::str::from_utf8(&ran.stdout).unwrap().trim(), version);
        }
        let state = Arc::new(state);
        if version == "2.0.0" && target == TargetHost::current() {
            let UninstallOutcome::Confirm { token, .. } =
                uninstall_reviewed(&state, ID.into(), None, false)
                    .await
                    .unwrap()
            else {
                panic!()
            };
            outdated = Some(token);
        }
        if version == "3.0.0" && target == TargetHost::current() {
            assert!(
                uninstall_reviewed(&state, ID.into(), outdated.take(), false)
                    .await
                    .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), program);
        }
        previous = program;
    }
    let (state, _, _) = setup_state(tmp.path());
    let state = Arc::new(state);
    let apps = crate::services::get_installed_apps(&state).await.unwrap();
    assert!(apps.iter().any(|a| a.app_id == ID && a.version == "3.0.0"));
    if target != TargetHost::current() {
        // The public uninstall facade deliberately rechecks the *running OS*;
        // the synthetic install target must not give Linux authority over a PE/Mach-O.
        let err = uninstall_reviewed(&state, ID.into(), None, false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("程序系统或架构不匹配"), "{err}");
        assert_eq!(fs::read(&path).unwrap(), previous);
        assert_eq!(fs::read(&neighbor).unwrap(), b"user preferences");
        return;
    }
    let UninstallOutcome::Confirm { token, .. } =
        uninstall_reviewed(&state, ID.into(), None, false)
            .await
            .unwrap()
    else {
        panic!()
    };
    uninstall_reviewed(&state, ID.into(), Some(token), false)
        .await
        .unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read(&neighbor).unwrap(), b"user preferences");
    let record = crate::services::uninstall_history_page(&state, 0, 20)
        .unwrap()
        .into_iter()
        .find(|r| r.app_id == ID && r.status == "removed")
        .unwrap();
    assert!(record.backup.is_none() && !record.can_restore);
    assert!(preview_action(&state, record.id, LifecycleAction::Restore)
        .await
        .is_err());
    assert!(!path.exists());
    assert_eq!(fs::read(&neighbor).unwrap(), b"user preferences");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
#[ignore = "scripts/test-linux-arch-releases.sh provides linked AArch64 and x86-64 CLI files"]
async fn real_architecture_selects_the_local_release_and_preserves_the_old_elf_on_mislabel() {
    use std::fs;
    let fixtures = PathBuf::from(std::env::var_os("YEZI_TEST_LINUX_ARCH_RELEASES").unwrap());
    let x86 = fs::read(fixtures.join("x86_64")).unwrap();
    let arm = fs::read(fixtures.join("aarch64")).unwrap();
    for (arch, name, expected, wrong) in [
        (DetectedArch::X86_64, "tool-linux-x86_64.zip", &x86, &arm),
        (DetectedArch::Aarch64, "tool-linux-aarch64.zip", &arm, &x86),
    ] {
        let target = TargetHost::new(DetectedOs::Linux, arch);
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(tmp.path());
        let zip = |bin: &[u8]| make_zip_bytes(&[("tool", bin), ("README.md", b"ordinary CLI")]);
        let srv = start_mock_github(MockReleaseSpec {
            tag_name: "1.0.0",
            assets: vec![
                ("tool-linux-x86_64.zip", 2_000_000, zip(&x86), true),
                ("tool-linux-aarch64.zip", 2_000_000, zip(&arm), true),
            ],
        })
        .await;
        let req = InstallRequest {
            app_id: "acme/tool".into(),
            ..Default::default()
        };
        let release = install_or_update_with_sources(
            None,
            &state,
            DetailSources {
                github_api_base: Some(&srv.base),
                forge: None,
            },
            req.clone(),
            target,
        )
        .await
        .unwrap();
        assert_eq!(release.asset_name, name);
        let entry = Path::new(&release.install_path);
        assert_eq!(fs::read(entry).unwrap(), *expected);
        let srv = start_mock_github(MockReleaseSpec {
            tag_name: "2.0.0",
            assets: vec![(name, 2_000_000, zip(wrong), true)],
        })
        .await;
        let source = DetailSources {
            github_api_base: Some(&srv.base),
            forge: None,
        };
        for explicit in [false, true] {
            let update = InstallRequest {
                mode: InstallMode::Update,
                asset_name: explicit.then(|| name.to_owned()),
                ..req.clone()
            };
            assert!(
                install_or_update_with_sources(None, &state, source, update, target)
                    .await
                    .is_err()
            );
            assert_eq!(fs::read(entry).unwrap(), *expected);
            assert_eq!(
                state
                    .db()
                    .unwrap()
                    .get_managed_record("acme/tool")
                    .unwrap()
                    .unwrap()
                    .version,
                "1.0.0"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn current_user_appx_release_requires_the_exact_registered_member_across_two_reopens() {
    use crate::installer::engine::{
        ExpectedProduct, ExternalEvidenceReader, ProductIdentity, ProgramEvidence,
    };
    use std::{
        fs,
        sync::{
            atomic::{AtomicUsize, Ordering},
            OnceLock,
        },
    };
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    static HANDOFFS: AtomicUsize = AtomicUsize::new(0);
    const FAMILY: &str = "YeziFixture_1234567890abc";
    const AUMID: &str = "YeziFixture_1234567890abc!Main";
    fn full(version: &str, arch: &str) -> String {
        format!("YeziFixture_{version}_{arch}__1234567890abc")
    }
    fn app(v: &str) -> PathBuf {
        ROOT.get().unwrap().join(full(v, "x64")).join("Fixture.exe")
    }
    fn register(v: &str, arch: &str, owner: &str, id: &str) {
        fs::write(
            ROOT.get().unwrap().join("registration"),
            format!("{v}\n{arch}\n{owner}\n{id}"),
        )
        .unwrap();
    }
    let tmp = yezi_net::test_support::private_tempdir();
    ROOT.set(tmp.path().canonicalize().unwrap()).unwrap();
    let evidence = ExternalEvidenceReader {
        #[cfg(target_os = "linux")]
        rpm_inventory: |_| None,
        installer: |p, _| {
            let zip = fs::File::open(p).ok()?;
            let mut archive = zip::ZipArchive::new(zip).ok()?;
            let mut version = String::new();
            std::io::Read::read_to_string(
                &mut archive.by_name("fixture-version").ok()?,
                &mut version,
            )
            .ok()?;
            Some(ExpectedProduct {
                product: format!("appx:{FAMILY}"),
                publisher: "CN=Fixture".into(),
                msi_code: None,
                msi_related: vec![],
                native_stamp: Some(format!(
                    "appx.v1:{}",
                    serde_json::json!({"members":[[full(&version,"x64"),AUMID],[full(&version,"arm64"),AUMID]]})
                )),
            })
        },
        candidates: |_| {
            let file = ROOT.get()?.join("registration");
            if !file.exists() {
                return Some(vec![]);
            }
            let s = fs::read_to_string(file).ok()?;
            Some(vec![app(s.lines().next()?)])
        },
        program: |entry| {
            let s = fs::read_to_string(ROOT.get()?.join("registration")).ok()?;
            let v: Vec<_> = s.lines().collect();
            if v.len() != 4 || app(v[0]) != entry {
                return None;
            }
            Some(ProgramEvidence {
                msi_registration: None,
                rpm_instance: None,
                native_stamp: Some(full(v[0], v[1])),
                identity: ProductIdentity {
                    product: format!("appx:{FAMILY}"),
                    publisher: v[2].into(),
                    component: v[3].into(),
                },
                version: Some(v[0].into()),
            })
        },
        located: |_, _| None,
        version: |_| None,
    };
    let mut env = recording_env(win_host(), |_, _, _| {
        HANDOFFS.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(crate::AppError::InstallNeedsVerification) })
    });
    env.external_evidence = evidence;
    let id = "acme/fixture";
    let name = "Fixture.msixbundle";
    for (i, version) in ["1.0.0.0", "1.1.0.0"].into_iter().enumerate() {
        let zip = make_zip_bytes(&[
            ("fixture-version", version.as_bytes()),
            ("AppxMetadata/AppxBundleManifest.xml", b"<Bundle/>"),
        ]);
        let release = start_mock_github(MockReleaseSpec {
            tag_name: if i == 0 { "v1" } else { "v2" },
            assets: vec![(name, 2_000_000, zip, true)],
        })
        .await;
        let (state, _, _) = setup_state(tmp.path());
        let req = InstallRequest {
            app_id: id.into(),
            mode: if i == 0 {
                InstallMode::Install
            } else {
                InstallMode::Update
            },
            ..Default::default()
        };
        // The exact same approved local asset can be retried manually after an
        // undispatched error, definite cancellation, or refusal. Startup does not dispatch.
        if i == 0 {
            static STEP: AtomicUsize = AtomicUsize::new(0);
            let mut retry = env;
            retry.run_external_installer = |_, _, _| {
                Box::pin(async {
                    match STEP.fetch_add(1, Ordering::SeqCst) {
                        0 => Err(crate::AppError::new("部署前无法打开本地系统服务")),
                        1 => Err(crate::AppError::AuthorizationCancelled),
                        2 => Err(crate::AppError::invalid_input("Windows 拒绝此包的签名")),
                        _ => panic!("reopened a terminal request without consent"),
                    }
                })
            };
            for n in 0..3 {
                let err = FIXTURE_APPX_DEPLOYMENT
                    .scope(
                        true,
                        install_or_update_with_sources(
                            None,
                            &state,
                            DetailSources {
                                github_api_base: Some(&release.base),
                                forge: None,
                            },
                            req.clone(),
                            retry,
                        ),
                    )
                    .await
                    .unwrap_err();
                assert!(match n {
                    0 => matches!(err, crate::AppError::Message(_)),
                    1 => err.is_cancelled(),
                    _ => matches!(err, crate::AppError::InvalidInput(_)),
                });
                assert!(state
                    .db()
                    .unwrap()
                    .pending_external_installations()
                    .unwrap()
                    .is_empty());
                let (reopened, _, _) = setup_state(tmp.path());
                crate::installer::engine::recheck_pending_external(&reopened, evidence)
                    .await
                    .unwrap();
                assert!(reopened
                    .db()
                    .unwrap()
                    .get_managed_record(id)
                    .unwrap()
                    .is_none());
                assert_eq!(STEP.load(Ordering::SeqCst), n + 1);
            }
        }
        if i == 1 {
            // A refused deployment returns its error without locking retries,
            // and an unexpected architecture registration is never committed.
            let mut refused = env;
            refused.run_external_installer = |_, _, _| {
                Box::pin(async {
                    let path = app("1.1.0.0");
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(&path, synthetic_pe(2, b"1.1.0.0")).unwrap();
                    register("1.1.0.0", "x86", "CN=Fixture", AUMID);
                    Err(crate::AppError::invalid_input("系统拒绝了此次部署"))
                })
            };
            let err = FIXTURE_APPX_DEPLOYMENT
                .scope(
                    true,
                    install_or_update_with_sources(
                        None,
                        &state,
                        DetailSources {
                            github_api_base: Some(&release.base),
                            forge: None,
                        },
                        req.clone(),
                        refused,
                    ),
                )
                .await
                .unwrap_err();
            assert!(matches!(err, crate::AppError::InvalidInput(_)), "{err:?}");
            assert!(err.to_string().contains("系统拒绝了此次部署"), "{err}");
            {
                let db = state.db().unwrap();
                assert!(db.pending_external_installations().unwrap().is_empty());
                assert_eq!(
                    db.get_managed_record(id).unwrap().unwrap().version,
                    "1.0.0.0"
                );
            }
            register("1.0.0.0", "x64", "CN=Fixture", AUMID);
        }
        let pending = FIXTURE_APPX_DEPLOYMENT
            .scope(
                true,
                install_or_update_with_sources(
                    None,
                    &state,
                    DetailSources {
                        github_api_base: Some(&release.base),
                        forge: None,
                    },
                    req.clone(),
                    env,
                ),
            )
            .await;
        assert!(
            matches!(pending, Err(crate::AppError::InstallNeedsVerification)),
            "{pending:?}"
        );
        // A pending receipt never deadlocks a manual retry.
        let again = FIXTURE_APPX_DEPLOYMENT
            .scope(
                true,
                install_or_update_with_sources(
                    None,
                    &state,
                    DetailSources {
                        github_api_base: Some(&release.base),
                        forge: None,
                    },
                    req,
                    env,
                ),
            )
            .await;
        assert!(
            matches!(again, Err(crate::AppError::InstallNeedsVerification)),
            "{again:?}"
        );
        assert_eq!(HANDOFFS.load(Ordering::SeqCst), (i + 1) * 2);
        drop(state);
        drop(release);
        let path = app(version);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, synthetic_pe(2, version.as_bytes())).unwrap();
        for (arch, owner, aid) in [
            ("x86", "CN=Fixture", AUMID),
            ("x64", "CN=Other", AUMID),
            ("x64", "CN=Fixture", "Other!App"),
        ] {
            register(version, arch, owner, aid);
            let (state, _, _) = setup_state(tmp.path());
            crate::installer::engine::recheck_pending_external(&state, evidence)
                .await
                .unwrap();
            let old = state.db().unwrap().get_managed_record(id).unwrap();
            assert_eq!(
                old.as_ref().map(|a| a.version.as_str()),
                if i == 0 { None } else { Some("1.0.0.0") }
            );
        }
        register(version, "x64", "CN=Fixture", AUMID);
        let (state, _, _) = setup_state(tmp.path());
        crate::installer::engine::recheck_pending_external(&state, evidence)
            .await
            .unwrap();
        drop(state);
        let (state, _, _) = setup_state(tmp.path());
        let db = state.db().unwrap();
        let installed = db.get_managed_record(id).unwrap().unwrap();
        assert_eq!(Path::new(&installed.install_path), path);
        assert_eq!(installed.version, version);
        assert!(installed.uninstall_command.is_none());
        assert!(db.installation(id).unwrap().removal_grant.is_none());
        assert!(db.pending_external_installations().unwrap().is_empty());
        assert_eq!(HANDOFFS.load(Ordering::SeqCst), (i + 1) * 2);
    }
    // Upgrade from Windows outside YeZi, then let the shared inventory adopt
    // the new registration before any new asset is allowed to be selected.
    let external_version = "2.0.0.0";
    let external_entry = app(external_version);
    fs::create_dir_all(external_entry.parent().unwrap()).unwrap();
    fs::write(
        &external_entry,
        synthetic_pe(2, external_version.as_bytes()),
    )
    .unwrap();
    let (state, _, _) = setup_state(tmp.path());
    let old_generation = state.db().unwrap().installation(id).unwrap().generation;
    for (owner, aid) in [("CN=Other", AUMID), ("CN=Fixture", "Other!App")] {
        register(external_version, "x64", owner, aid);
        crate::installer::managed::load_inventory_with_external_evidence(&state, evidence)
            .await
            .unwrap();
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_managed_record(id)
                .unwrap()
                .unwrap()
                .version,
            "1.1.0.0"
        );
        assert_eq!(
            state.db().unwrap().installation(id).unwrap().generation,
            old_generation
        );
    }
    register(external_version, "x64", "CN=Fixture", AUMID);
    let observed =
        crate::installer::managed::load_inventory_with_external_evidence(&state, evidence)
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.app_id == id)
            .unwrap();
    assert_eq!(observed.version, external_version);
    assert_eq!(Path::new(&observed.install_path), external_entry);
    assert!(observed.asset_name.is_empty() && observed.asset_sha256.is_empty());
    assert!(observed.uninstall_command.is_none());
    drop(state);

    let version = "3.0.0.0";
    let msi = "Fixture-x64.msi";
    let setup = "Fixture-setup-x64.exe";
    let requests = RequestLog::default();
    let retired = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let released = start_mock_github_asset_identity(
        MockReleaseSpec {
            tag_name: "v3",
            assets: vec![
                (
                    name,
                    2_000_000,
                    make_zip_bytes(&[
                        ("fixture-version", version.as_bytes()),
                        ("AppxMetadata/AppxBundleManifest.xml", b"<Bundle/>"),
                    ]),
                    true,
                ),
                (
                    msi,
                    2_000_000,
                    b"dummy MSI (must not download)".to_vec(),
                    true,
                ),
                (
                    setup,
                    2_000_000,
                    synthetic_pe(2, b"dummy EXE (must not download)"),
                    true,
                ),
            ],
        },
        Some(requests.clone()),
        false,
        Some(retired.clone()),
        None,
    )
    .await;
    let (state, _, _) = setup_state(tmp.path());
    let reread = state.db().unwrap().get_managed_record(id).unwrap().unwrap();
    assert_eq!(reread.install_method, "appx_observed");
    assert!(reread.asset_sha256.is_empty());
    let binding = state.db().unwrap().installation(id).unwrap();
    assert!(binding.generation > old_generation && binding.removal_grant.is_none());
    let sources = DetailSources {
        github_api_base: Some(&released.base),
        forge: None,
    };
    // The real chooser offers v3 only after the current detail has been
    // displayed; an explicit request consumes that metadata, not stale v1.1.
    let mut displayed =
        crate::repositories::detail_service::resolve_app_detail(&state, sources, id, true)
            .await
            .unwrap();
    assert!([name, msi, setup]
        .iter()
        .all(|n| displayed.releases.iter().any(|a| a.name == *n)));
    crate::installer::capabilities::InstallEnvironment {
        windows_app_deployment: true,
        ..Default::default()
    }
    .project(&mut displayed, env.host);
    {
        let db = state.db().unwrap();
        crate::installer::managed::project_observed_package_choice(&db, id, &mut displayed)
            .unwrap();
    }
    let requested = displayed.releases.iter().find(|a| a.name == name).unwrap();
    let declared = requested.sha256.as_deref().unwrap();
    let choice = format!(
        "appx-choice:{}",
        hex::encode(requested.actions.unwrap().observed_package_choice.unwrap())
    );
    assert!(displayed
        .releases
        .iter()
        .filter(|a| a.name != name)
        .all(|a| a.actions.unwrap().observed_package_choice.is_none()));
    // Windows changed the registration outside YeZi. Automatic updates must
    // stop before downloading until the user explicitly selects a package.
    let automatic = InstallRequest {
        app_id: id.into(),
        mode: InstallMode::Update,
        ..Default::default()
    };
    let blocked = FIXTURE_APPX_DEPLOYMENT
        .scope(
            true,
            install_or_update_with_sources(None, &state, sources, automatic.clone(), env),
        )
        .await
        .unwrap_err();
    assert!(
        blocked.to_string().contains("在 YeZi 之外更新"),
        "{blocked}"
    );
    assert!(!requests
        .lock()
        .unwrap()
        .iter()
        .any(|entry| entry.starts_with(&format!("GET /dl/{name} "))));
    assert!(state
        .db()
        .unwrap()
        .pending_external_installations()
        .unwrap()
        .is_empty());
    let retryable = InstallRequest {
        asset_name: Some(name.into()),
        binding_token: Some(choice),
        ..automatic
    };
    retired.store(true, Ordering::SeqCst);
    let withdrawn = FIXTURE_APPX_DEPLOYMENT
        .scope(
            true,
            install_or_update_with_sources(None, &state, sources, retryable.clone(), env),
        )
        .await
        .unwrap_err();
    assert!(withdrawn.to_string().contains("410"), "{withdrawn}");
    retired.store(false, Ordering::SeqCst);
    assert_eq!(HANDOFFS.load(Ordering::SeqCst), 4);
    // The existing failed task may explicitly retry the same selection after
    // Windows definitively rejected it and the complete baseline still matches.
    env.run_external_installer = |_, _, _| {
        Box::pin(async {
            if HANDOFFS.fetch_add(1, Ordering::SeqCst) == 4 {
                return Err(crate::AppError::invalid_input(
                    "Windows declined the first request",
                ));
            }
            let path = app("3.0.0.0");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, synthetic_pe(2, b"3.0.0.0")).unwrap();
            register("3.0.0.0", "x64", "CN=Fixture", AUMID);
            Ok(())
        })
    };
    let refused = FIXTURE_APPX_DEPLOYMENT
        .scope(
            true,
            install_or_update_with_sources(None, &state, sources, retryable.clone(), env),
        )
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("declined the first request"));
    {
        let db = state.db().unwrap();
        assert!(db.pending_external_installations().unwrap().is_empty());
        assert_eq!(
            db.get_installed_app(id).unwrap().unwrap().version,
            external_version
        );
        assert_eq!(db.installation(id).unwrap().generation, binding.generation);
    }
    assert_eq!(HANDOFFS.load(Ordering::SeqCst), 5);
    let done = FIXTURE_APPX_DEPLOYMENT
        .scope(
            true,
            install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&released.base),
                    forge: None,
                },
                retryable,
                env,
            ),
        )
        .await
        .unwrap();
    assert!(!requests.lock().unwrap().iter().any(|entry| [msi, setup]
        .iter()
        .any(|filename| entry.starts_with(&format!("GET /dl/{filename} ")))));
    assert_eq!(done.version, version);
    assert_eq!(done.asset_sha256, declared);
    assert_eq!(Path::new(&done.install_path), app(version));
    assert!(done.uninstall_command.is_none());
    {
        let db = state.db().unwrap();
        let saved = db.get_installed_app(id).unwrap().unwrap();
        assert_eq!(saved.version, done.version);
        assert_eq!(saved.install_path, done.install_path);
        assert_eq!(saved.asset_sha256, done.asset_sha256);
        assert_eq!(saved.install_scope, done.install_scope);
        assert_eq!(saved.uninstall_command, done.uninstall_command);
        assert_eq!(HANDOFFS.load(Ordering::SeqCst), 6);
        assert!(db.pending_external_installations().unwrap().is_empty());
        let stamp:String=db.query_scalar_opt("SELECT json_extract(o.snapshot,'$.full') FROM lifecycle_operations o JOIN installation_instances i USING(app_id,installation_id,generation) WHERE i.app_id=?1 AND o.kind='appx_deploy'",[id]).unwrap().unwrap();
        assert_eq!(stamp, full(version, "x64"));
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "scripts/test-rpm-coinstall-retry.sh supplies an unprivileged privately mounted RPM database"]
fn real_rpm_multilib_guard_and_missing_dependency_retry() {
    use crate::installer::platform::linux::rpm_fixture::Probe;
    use std::{fs, process::Command};
    const PACKAGE: &str = "yezi-048-multi";
    let dir = PathBuf::from(std::env::var_os("YEZI_MULTI_ROOT").unwrap())
        .canonicalize()
        .unwrap();
    assert!(dir.starts_with(std::env::temp_dir()));
    let root = dir.join("root");
    let exe = dir.join("query");
    let probe = Probe {
        root: &root,
        executable: &exe,
    };
    let archive = |name: &str, arch: &str, v: &str| {
        dir.join(format!("build/RPMS/{arch}/{name}-{v}-1.{arch}.rpm"))
    };
    let run = |args: &[&str]| Command::new(&exe).args(args).output().unwrap();
    let read = |arch: &str| {
        let q = run(&[
            "-q",
            "--qf",
            "%{NEVRA}|%{DBINSTANCE}|%{INSTALLTID}",
            "--",
            &format!("{PACKAGE}.{arch}"),
        ]);
        assert!(q.status.success());
        (
            q.stdout,
            fs::read(root.join(format!("opt/{PACKAGE}/{arch}/version"))).unwrap(),
        )
    };
    let update = archive(PACKAGE, "x86_64", "2");
    let old_x64 = read("x86_64");
    let old_i686 = read("i686");
    assert!(probe.install_flag(&update).unwrap_err().contains("架构"));
    assert!(probe
        .install_flag(&archive("yezi-048-replaces", "x86_64", "1"))
        .unwrap_err()
        .contains("替换"));
    assert_eq!(old_x64, read("x86_64"));
    assert_eq!(old_i686, read("i686"));
    // The fixture owner explicitly removes only its own known disposable i686
    // instance. This is deliberately not a YeZi install/remove decision.
    assert!(run(&["-e", "--", &format!("{PACKAGE}.i686")])
        .status
        .success());
    let update_args = [
        probe.install_flag(&update).unwrap(),
        "--",
        update.to_str().unwrap(),
    ];
    assert_eq!(update_args[0], "-U");
    let failed = run(&update_args);
    assert!(
        !failed.status.success()
            && String::from_utf8_lossy(&failed.stderr).contains("yezi-048-runtime-data")
    );
    assert_eq!(old_x64, read("x86_64"));
    let dependency = archive("yezi-048-runtime-data", "x86_64", "1");
    let fresh = probe.install_flag(&dependency).unwrap();
    assert_eq!(fresh, "-i");
    assert!(run(&[fresh, "--", dependency.to_str().unwrap()])
        .status
        .success());
    assert!(run(&[
        probe.install_flag(&update).unwrap(),
        "--",
        update.to_str().unwrap()
    ])
    .status
    .success());
    let new = read("x86_64");
    assert_ne!(old_x64.0, new.0);
    assert_eq!(new.1, b"x86_64-2\n");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
#[tokio::test]
#[ignore = "scripts/test-linux-runtime-releases.sh builds six genuine libc/CPU release files"]
async fn six_real_elf_runtime_and_architecture_assets_follow_release_selection() {
    use std::{fs, process::Command};
    let fixture = PathBuf::from(std::env::var_os("YEZI_TEST_RUNTIME_RELEASES").unwrap());
    let mut assets = vec![];
    for cpu in ["x86_64", "aarch64"] {
        for abi in ["gnu", "musl", "static"] {
            let name = format!("tool-linux-{cpu}-{abi}.zip");
            let bytes = fs::read(fixture.join(format!("{cpu}-{abi}"))).unwrap();
            assets.push((name, bytes));
        }
    }
    let release = start_mock_github(MockReleaseSpec {
        tag_name: "1.0.0",
        assets: assets
            .iter()
            .map(|(n, b)| {
                (
                    n.as_str(),
                    2_000_000,
                    make_zip_bytes(&[("tool", b.as_slice())]),
                    true,
                )
            })
            .collect(),
    })
    .await;
    for (cpu, arch) in [
        ("x86_64", DetectedArch::X86_64),
        ("aarch64", DetectedArch::Aarch64),
    ] {
        let host = TargetHost::new(DetectedOs::Linux, arch);
        for explicit in [None, Some("gnu"), Some("musl"), Some("static")] {
            let tmp = yezi_net::test_support::private_tempdir();
            let (state, _, _) = setup_state(tmp.path());
            let chosen = explicit.map(|abi| format!("tool-linux-{cpu}-{abi}.zip"));
            let result = install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&release.base),
                    forge: None,
                },
                InstallRequest {
                    app_id: "acme/tool".into(),
                    asset_name: chosen.clone(),
                    ..Default::default()
                },
                host,
            )
            .await;
            // A foreign CPU preview has no evidence about its installed libc.
            // All three formats belong to the same product/channel, so a tie
            // must not publish any build. The real host still chooses its GNU build.
            if host != TargetHost::current() && explicit.is_none() {
                assert!(
                    result.unwrap_err().to_string().contains("没有唯一适合"),
                    "foreign {cpu} preview must not guess its runtime"
                );
                assert!(state
                    .db()
                    .unwrap()
                    .get_managed_record("acme/tool")
                    .unwrap()
                    .is_none());
                continue;
            }
            if cpu == "x86_64"
                && explicit == Some("musl")
                && !Path::new("/lib/ld-musl-x86_64.so.1").exists()
            {
                assert!(result.unwrap_err().to_string().contains("加载器"));
                assert!(state
                    .db()
                    .unwrap()
                    .get_managed_record("acme/tool")
                    .unwrap()
                    .is_none());
                continue;
            }
            let installed =
                result.unwrap_or_else(|e| panic!("CPU={cpu}; explicit={explicit:?}: {e}"));
            if let Some(chosen) = chosen {
                assert_eq!(installed.asset_name, chosen);
            }
            if explicit.is_none() && cpu == "x86_64" {
                assert!(
                    installed.asset_name.ends_with("-gnu.zip"),
                    "{}",
                    installed.asset_name
                );
            }
            assert!(installed.asset_name.contains(cpu));
            let actual = assets
                .iter()
                .find(|(n, _)| n == &installed.asset_name)
                .unwrap();
            assert_eq!(fs::read(&installed.install_path).unwrap(), actual.1);
            if cpu == "x86_64" {
                let run = Command::new(&installed.install_path).output().unwrap();
                assert!(run.status.success());
                assert_eq!(run.stdout, b"release-runtime\n");
            }
            let (reopened, _, _) = setup_state(tmp.path());
            let row = reopened
                .db()
                .unwrap()
                .get_managed_record("acme/tool")
                .unwrap()
                .unwrap();
            assert_eq!(row.asset_name, installed.asset_name);
            assert_eq!(row.install_path, installed.install_path);
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn win32_msi_pending_reopens_only_the_original_product_in_its_view() {
    use crate::installer::engine::{
        ExpectedProduct, ExternalEvidenceReader, ProductIdentity, ProgramEvidence,
    };
    use std::{
        fs,
        sync::{
            atomic::{AtomicUsize, Ordering},
            OnceLock,
        },
    };
    const APP: &str = "fixture/scope-tool";
    const OLD: &str = "{f6e0de79-f120-4f8e-a6a5-453424df6978}";
    const NEXT: &str = "{f1fb5efb-1f69-4dd7-b7b9-dd33a4882519}";
    const OTHER: &str = "{af63c4df-ffcc-44e3-8877-6659dde43fab}";
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn registration(path: &Path) -> Option<ProgramEvidence> {
        let info = fs::read_to_string(path.with_extension("registration")).ok()?;
        let [scope, code, version, vendor]: [&str; 4] =
            info.split('|').collect::<Vec<_>>().try_into().ok()?;
        if vendor.is_empty() {
            // A real PE without VERSIONINFO has no independently readable
            // ProductName/CompanyName/InternalName through the Windows reader.
            return None;
        }
        Some(ProgramEvidence {
            msi_registration: Some(
                serde_json::from_value(serde_json::json!({"scope":scope,"code":code})).ok()?,
            ),
            native_stamp: None,
            rpm_instance: None,
            identity: ProductIdentity {
                product: "scope tool".into(),
                publisher: vendor.into(),
                component: "scope-tool".into(),
            },
            version: (!version.is_empty()).then(|| version.into()),
        })
    }
    let temp = yezi_net::test_support::private_tempdir();
    let root = temp.path().canonicalize().unwrap();
    ROOT.set(root.clone()).unwrap();
    let no_version_pe = std::env::var_os("YEZI_TEST_WINDOWS_SETUP")
        .map(|root| {
            let path = PathBuf::from(root).join("v2/x64/windows.exe");
            // The shared linker harness confirms this sample has no resource
            // directory. Only metadata observations are substituted below.
            let info = yezi_desktop::installer::pe_sniff::inspect_exe_file(&path);
            assert!(info.is_pe);
            assert_eq!(
                info.subsystem,
                yezi_desktop::installer::pe_sniff::PeSubsystem::Gui
            );
            fs::read(path).unwrap()
        })
        .unwrap_or_else(|| synthetic_pe(2, b"ordinary unversioned entry"));
    let row = |dir: &str, scope: &str, code: &str, version: &str, vendor: &str| {
        let p = root.join(dir).join("scope-tool.exe");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let generated;
        let bytes = if version.is_empty() {
            &no_version_pe
        } else {
            generated = synthetic_pe(2, version.as_bytes());
            &generated
        };
        fs::write(&p, bytes).unwrap();
        fs::write(
            p.with_extension("registration"),
            format!("{scope}|{code}|{version}|{vendor}"),
        )
        .unwrap();
        p
    };
    let user = row("user", "user", OLD, "1.0.0", "vendor");
    let other = row("machine32", "machine32", OTHER, "2.0.0", "other vendor");
    let stable = fs::read(&other).unwrap();
    let other_registry = fs::read(other.with_extension("registration")).unwrap();
    let env = EngineEnv {
        host: win_host(),
        external_evidence: ExternalEvidenceReader {
            installer: |file, kind| {
                if kind != &AssetKind::Msi
                    || fs::read(file).ok()?.as_slice() != b"fixture MSI metadata"
                {
                    return None;
                }
                Some(ExpectedProduct {
                    product: "scope tool".into(),
                    publisher: "vendor".into(),
                    msi_code: Some(NEXT.into()),
                    msi_related: vec![OLD.into()],
                    native_stamp: None,
                })
            },
            candidates: |_| {
                Some(
                    ["user", "machine32", "machine64"]
                        .iter()
                        .map(|d| ROOT.get().unwrap().join(d).join("scope-tool.exe"))
                        .filter(|p| p.with_extension("registration").is_file())
                        .collect(),
                )
            },
            program: registration,
            #[cfg(target_os = "linux")]
            rpm_inventory: |_| None,
            located: |_, _| None,
            version: |_| None,
        },
        run_external_installer: |_, kind, _| {
            assert_eq!(kind, &AssetKind::Msi);
            CALLS.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                // The tested status comes from a controlled handoff process,
                // not actual UAC or a Windows runtime on the Linux runner.
                let action = fs::read_to_string(ROOT.get().unwrap().join("result")).unwrap();
                let status = std::process::Command::new("/bin/sh")
                    .args(["-c", "exit \"$1\"", "fixture", &action])
                    .status()
                    .unwrap();
                match status.code() {
                    Some(1) => Err(crate::AppError::invalid_input("authorization denied")),
                    Some(2) => Err(crate::AppError::AuthorizationCancelled),
                    Some(0) => Err(crate::AppError::RestartRequired(3010)),
                    unexpected => panic!("unexpected fixture status: {unexpected:?}"),
                }
            })
        },
    };
    let srv = start_mock_github(MockReleaseSpec {
        tag_name: "2.0.0",
        assets: vec![(
            "scope-tool-2.0.0-windows-x64.msi",
            5_000_000,
            b"fixture MSI metadata".to_vec(),
            true,
        )],
    })
    .await;
    let source = || DetailSources {
        github_api_base: Some(&srv.base),
        forge: None,
    };
    let req = || InstallRequest {
        app_id: APP.into(),
        mode: InstallMode::Update,
        ..Default::default()
    };
    let (s, _, _) = setup_state(&root);
    crate::installer::managed::record_installed(
        &s.db().unwrap(),
        &InstalledApp {
            app_id: APP.into(),
            app_name: "Scope Tool".into(),
            version: "1.0.0".into(),
            version_source: crate::models::VersionSource::Auto,
            installed_at: 1,
            install_method: "msi".into(),
            install_path: user.display().to_string(),
            install_scope: Some(crate::models::InstallScope::SystemInstaller),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        },
    )
    .unwrap();
    for action in ["1", "2", "0"] {
        fs::write(root.join("result"), action).unwrap();
        let result = install_or_update_with_sources(None, &s, source(), req(), env)
            .await
            .unwrap_err();
        match action {
            "1" => assert!(
                result.to_string().contains("authorization denied"),
                "{result:?}"
            ),
            "2" => assert!(result.is_cancelled()),
            _ => assert!(
                matches!(result, crate::AppError::RestartRequired(3010)),
                "{result:?}"
            ),
        }
        assert_eq!(
            s.db()
                .unwrap()
                .get_managed_record(APP)
                .unwrap()
                .unwrap()
                .version,
            "1.0.0"
        );
    }
    let again = install_or_update_with_sources(None, &s, source(), req(), env)
        .await
        .unwrap_err();
    assert!(
        matches!(again, crate::AppError::RestartRequired(3010)),
        "{again:?}"
    );
    let original_instance = s.db().unwrap().installation(APP).unwrap().installation_id;
    drop(s);
    // The real file appears before sufficient version/product evidence.
    // No name, pathname, changed file, or guessed upstream tag alone settles it.
    row("machine64", "machine64", NEXT, "2.0.0", "vendor");
    let total_queries = srv.hits();
    for (scope, version, publisher, confirmed) in [
        ("user", "", "", false),
        ("user", "", "vendor", false),
        ("user", "2.0.0", "other vendor", false),
        ("machine64", "2.0.0", "vendor", false),
        ("user", "2.0.0", "vendor", true),
    ] {
        row("user", scope, NEXT, version, publisher);
        let (reopening, _, _) = setup_state(&root);
        crate::services::installer_query::get_installed_apps_with_external_evidence(
            &reopening,
            env.external_evidence,
        )
        .await
        .unwrap();
        let app = reopening
            .db()
            .unwrap()
            .get_managed_record(APP)
            .unwrap()
            .unwrap();
        assert_eq!(app.version, if confirmed { "2.0.0" } else { "1.0.0" });
        let installation = reopening.db().unwrap().installation(APP).unwrap();
        assert_eq!(installation.installation_id, original_instance);
        assert!(installation.removal_grant.is_none());
        assert_eq!(srv.hits(), total_queries, "confirmation cannot fetch again");
        assert_eq!(Path::new(&app.install_path), user);
        assert_eq!(
            app.install_scope,
            Some(crate::models::InstallScope::SystemInstaller)
        );
    }
    assert_eq!(fs::read(&other).unwrap(), stable);
    assert_eq!(
        fs::read(other.with_extension("registration")).unwrap(),
        other_registry
    );
    assert_eq!(
        CALLS.load(Ordering::SeqCst),
        3,
        "explicit deny/cancel may be retried but a pending install may not relaunch"
    );
}

#[cfg(test)]
#[tokio::test]
async fn split_download_binds_displayed_release_and_asset_before_any_transfer() {
    use crate::{
        installer::download,
        models::ReleaseTarget,
        test_support::{serve, Reply},
    };
    let data = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(data.path());
    let id = "yetone/cumora";
    let item = split_fixture();
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let bytes = vec![b'x'; 5_000_000];
    let sha = crate::sha256_digest_hex(&bytes);
    let asset = serve(move |_| Reply::ok(bytes.clone())).await;
    let name = "Cumora-Setup-0.21.1.exe";
    let url = format!("{}/{name}", asset.base);
    let release = serde_json::json!({"node_id":"R1","tag_name":"v0.21.1","assets":[{"id":9,"name":name,"browser_download_url":url,"size":5_000_000,"digest":format!("sha256:{sha}")}]});
    let phase = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let remote = phase.clone();
    let server = serve(move |req| {
        if req.starts_with("GET /repos/yetone/cumora-releases/releases/latest ") {
            let mut response = release.clone();
            match remote.load(std::sync::atomic::Ordering::SeqCst) {
                1 => response["assets"][0]["id"] = serde_json::json!(10),
                2 => response["assets"] = serde_json::json!([]),
                3 => response["node_id"] = serde_json::json!("R2"),
                4 => return Reply::status("404 Not Found"),
                _ => {}
            }
            Reply::ok(response.to_string())
        } else if req.starts_with("GET /repos/yetone/cumora-releases/releases?") {
            Reply::ok("[]")
        } else if req.starts_with("GET /repos/yetone/cumora ") {
            Reply::ok(r#"{"private":false}"#)
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    let mut expected = ReleaseTarget {
        default_asset: None,
        candidates: None,
        digests: Default::default(),
        app_id: id.into(),
        repo: "yetone/cumora-releases".into(),
        id: "R1".into(),
        tag: "v0.21.1".into(),
        assets: None,
    };
    let host = SourcesHost {
        state: &state,
        sources: DetailSources {
            github_api_base: Some(&server.base),
            forge: None,
        },
        system_tools: false,
    };
    let run = async |target: ReleaseTarget| {
        download::download_bound(state.events.as_ref(), &host, id, Some(name), Some(&target)).await
    };
    let mut checked = expected.clone();
    checked.digests.insert(name.into(), "0".repeat(64));
    let error = download::download_bound(state.events.as_ref(), &host, id, None, Some(&checked))
        .await
        .unwrap_err();
    assert!(matches!(error, crate::AppError::ReleaseChanged));
    let mut replaced = expected.clone();
    replaced.assets = Some([(name.into(), "old".into())].into());
    for wrong in [
        replaced,
        ReleaseTarget {
            digests: Default::default(),
            app_id: "other/product".into(),
            ..expected.clone()
        },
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
    let mut stale = detail;
    stale.is_stale = Some(true);
    stale.release_target = Some(expected.clone().into());
    crate::services::catalog_detail::project_release(&state, id, &mut stale).unwrap();
    assert!(stale.release_target.is_none());
    assert_eq!(stale.releases[0].name, name);
    assert!(stale.releases[0].download_url.is_empty());
    assert!(stale.releases[0].actions.is_none());
    stale.release.as_mut().unwrap().repo = "old/builds".into();
    crate::services::catalog_detail::project_release(&state, id, &mut stale).unwrap();
    assert!(stale.releases.is_empty());
    for changed in 1..=4 {
        phase.store(changed, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(
            run(expected.clone()).await,
            Err(crate::AppError::ReleaseChanged)
        ));
        assert_eq!(asset.hits(), 0);
    }
    phase.store(0, std::sync::atomic::Ordering::SeqCst);
    let receipt = run(expected).await.unwrap();
    assert!(receipt.verified);
    assert_eq!(receipt.sha256, sha);
    assert!(receipt.file_name.starts_with("yetonecumora_"));
    assert_eq!(asset.hits(), 1);
}

fn split_fixture() -> yezi_model::CatalogItem {
    if let Ok(dir) = std::env::var("YEZI_052_FIXTURE_DIR") {
        let data = std::fs::read(std::path::Path::new(&dir).join("catalog.json")).unwrap();
        return serde_json::from_slice::<Vec<yezi_model::CatalogItem>>(&data)
            .unwrap()
            .remove(0);
    }
    serde_json::from_str(include_str!("../../../tests/fixtures/split_release.json")).unwrap()
}

#[tokio::test]
async fn split_managed_update_and_rustdesk_control_keep_source_ids_after_restart() {
    let legacy: Vec<yezi_model::CatalogItem> =
        serde_json::from_str(crate::db::catalog::embedded_catalog_json()).unwrap();
    let rustdesk = legacy
        .into_iter()
        .find(|item| item.id == "rustdesk/rustdesk")
        .unwrap();
    for (item, tag, name) in [
        (split_fixture(), "v0.21.1", "Cumora-Setup-0.21.1.exe"),
        (rustdesk, "1.5.5", "rustdesk-1.5.5-x86_64.exe"),
    ] {
        let tmp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(tmp.path());
        let id = item.id.clone();
        let repo = item.effective_release_repo().unwrap().to_ascii_lowercase();
        {
            use crate::github::catalog_service::{CatalogSnapshot, CatalogVia};
            let db = state.db().unwrap();
            let url = crate::config::get_project_config()
                .catalog
                .default_source_url
                .clone();
            let direct = CatalogSnapshot {
                url: url.clone(),
                items: vec![item],
                etag: Some("fixture".into()),
                via: CatalogVia::Direct,
            };
            db.with_immediate_transaction(|| {
                state
                    .catalog
                    .reconcile_sources(&db, Some(&url), &[], &[direct])
            })
            .unwrap();
        }
        drop(state);
        let (state, _, _) = setup_state(tmp.path());
        state.catalog.sync_from_db(&state.db().unwrap()).unwrap();
        let zip_name = format!("{}-windows-x86_64.zip", id.split_once('/').unwrap().1);
        let exe = format!("{}.exe", id.split_once('/').unwrap().1);
        for (version, mode) in [("0.1.0", InstallMode::Install), (tag, InstallMode::Update)] {
            let payload = make_zip_bytes(&[
                (&exe, &synthetic_pe(2, version.as_bytes())),
                ("data.json", version.as_bytes()),
            ]);
            let sha = sha256_hex(&payload);
            let binary = serve(move |_| Reply::ok(payload.clone())).await;
            let url = format!("{}/{zip_name}", binary.base);
            let base = format!("/repos/{repo}/releases/latest");
            let raw = serde_json::json!({"node_id":version,"tag_name":version,"assets":[{"id":11,"name":zip_name,"size":2000000,"browser_download_url":url,"digest":format!("sha256:{sha}")}]});
            let replaced = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let phase = replaced.clone();
            let api = serve(move |req| {
                if req.contains(&base) {
                    let mut response = raw.clone();
                    if phase.load(std::sync::atomic::Ordering::SeqCst) {
                        response["assets"][0]["id"] = serde_json::json!(12);
                    }
                    Reply::ok(response.to_string())
                } else if req.contains("/releases") {
                    Reply::status("404 Not Found")
                } else {
                    Reply::ok(r#"{"private":false}"#)
                }
            })
            .await;
            let sources = DetailSources {
                github_api_base: Some(&api.base),
                forge: None,
            };
            let target = if mode == InstallMode::Update {
                let report =
                    crate::services::updates_check::check_for_updates_inner(&state, true, sources)
                        .await
                        .unwrap();
                let checked = report
                    .items
                    .into_iter()
                    .find(|row| row.app_id == id)
                    .unwrap();
                let target = checked.release_target.clone().unwrap();
                assert_eq!(target.repo, repo);
                assert_eq!(target.id, version);
                assert_eq!(
                    state.db().unwrap().get_cached_updates().unwrap()[0]
                        .release_target
                        .as_ref(),
                    Some(&target)
                );
                Some(target)
            } else {
                None
            };
            let request = InstallRequest {
                app_id: id.clone(),
                mode,
                expected_version: (mode == InstallMode::Update).then(|| version.into()),
                release_target: target,
                quick_install: mode == InstallMode::Install,
                ..Default::default()
            };
            if mode == InstallMode::Update {
                let legacy = InstallRequest {
                    app_id: id.clone(),
                    mode,
                    ..Default::default()
                };
                let error =
                    install_or_update_with_sources(None, &state, sources, legacy, win_host())
                        .await
                        .unwrap_err();
                assert!(matches!(error, crate::AppError::ReleaseChanged), "{error}");
                replaced.store(true, std::sync::atomic::Ordering::SeqCst);
                let error = install_or_update_with_sources(
                    None,
                    &state,
                    sources,
                    request.clone(),
                    win_host(),
                )
                .await
                .unwrap_err();
                assert!(matches!(error, crate::AppError::ReleaseChanged), "{error}");
                replaced.store(false, std::sync::atomic::Ordering::SeqCst);
            } else {
                let mut unbound = request.clone();
                unbound.quick_install = false;
                let error =
                    install_or_update_with_sources(None, &state, sources, unbound, win_host())
                        .await
                        .unwrap_err();
                assert!(matches!(error, crate::AppError::ReleaseChanged), "{error}");
            }
            assert_eq!(binary.hits(), 0);
            let installed =
                install_or_update_with_sources(None, &state, sources, request, win_host())
                    .await
                    .unwrap();
            assert_eq!(installed.app_id, id);
            assert_eq!(installed.version, version);
            assert_eq!(binary.hits(), 1);
            assert!(api
                .requests()
                .join("")
                .contains(&format!("/repos/{repo}/releases/latest")));
            assert!(state
                .db()
                .unwrap()
                .get_installed_app(&id)
                .unwrap()
                .is_some());
        }
        let latest = format!("/repos/{repo}/releases/latest");
        let release = serde_json::json!({
            "id":if id=="yetone/cumora" {494102258} else {9002},"tag_name":tag,
            "html_url":format!("https://github.com/{repo}/releases/tag/{tag}"),
            "assets":[{"id":12,"name":name,"size":5_000_000,
                "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{name}")}]
        });
        let api = serve(move |req| {
            if req.contains(&latest) {
                Reply::ok(release.to_string())
            } else if req.contains("/releases") {
                Reply::status("404 Not Found")
            } else {
                Reply::ok(r#"{"private":false}"#)
            }
        })
        .await;
        let sources = DetailSources {
            github_api_base: Some(&api.base),
            forge: None,
        };
        let mut detail =
            crate::repositories::detail_service::resolve_app_detail(&state, sources, &id, true)
                .await
                .unwrap();
        crate::installer::capabilities::for_host(&state)
            .await
            .unwrap()
            .project(&mut detail, win_host());
        crate::release_assets::rank::project_default_asset(&mut detail.releases, win_host());
        crate::services::catalog_detail::project_release(&state, &id, &mut detail).unwrap();
        assert_eq!(
            detail
                .release_target
                .as_ref()
                .unwrap()
                .default_asset
                .as_deref(),
            Some(name)
        );
        if let Ok(dir) = std::env::var("YEZI_052_FIXTURE_DIR") {
            std::fs::write(
                Path::new(&dir).join(format!("{}.detail.json", detail.core.repo)),
                serde_json::to_vec(&detail).unwrap(),
            )
            .unwrap();
        }
        assert_eq!(detail.releases[0].name, name);
        assert_eq!(detail.core.id, id);
        assert!(api
            .requests()
            .join("")
            .contains(&format!("/repos/{repo}/releases/latest")));
    }
}

#[tokio::test]
async fn split_empty_assets_preserve_the_real_release_without_following_body_links() {
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let item = split_fixture();
    let id = item.id.clone();
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let page = "https://github.com/yetone/cumora-releases/releases/tag/v0.21.1";
    let api = serve(move |req| {
        if req.starts_with("GET /repos/yetone/cumora-releases/releases/latest ") {
            Reply::ok(
                serde_json::json!({
                    "id":494102258, "tag_name":"v0.21.1", "html_url":page,
                    "body":"[Windows](https://example.org/setup.exe)", "assets":[]
                })
                .to_string(),
            )
        } else if req.starts_with("GET /repos/yetone/cumora ") {
            Reply::ok(r#"{"private":false}"#)
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    let sources = DetailSources {
        github_api_base: Some(&api.base),
        forge: None,
    };
    crate::repositories::detail_service::resolve_app_detail(&state, sources, &id, true)
        .await
        .unwrap();
    let detail = crate::services::get_app_details(&state, id.clone(), false)
        .await
        .unwrap();
    let release = detail.release.unwrap();
    assert_eq!(release.status, crate::models::ReleaseStatus::NoMatch);
    assert_eq!(release.page.as_deref(), Some(page));
    assert_eq!(detail.core.latest_version, "v0.21.1");
    assert!(detail.releases.is_empty());
    assert!(!api.requests().join("").contains("/cumora/releases"));
}

#[tokio::test]
async fn split_update_rejects_replacement_and_removal_from_rest_graphql_and_cache_before_transfer()
{
    use crate::installer::download;
    for (method, name) in [
        ("setup_exe", "widget-setup.exe"),
        ("portable_zip", "widget-windows-x64.zip"),
        ("deb", "widget_2_amd64.deb"),
        ("rpm", "widget-2.x86_64.rpm"),
    ] {
        let temp = yezi_net::test_support::private_tempdir();
        let (state, _, _) = setup_state(temp.path());
        let id = "acme/widget";
        let mut item = split_fixture();
        item.id = id.into();
        item.owner = "acme".into();
        item.repo = "widget".into();
        item.release_repo = Some("acme/builds".into());
        state
            .catalog
            .apply_remote_manifest(&state.db().unwrap(), &[item], None)
            .unwrap();
        seed_installed(
            &state,
            InstalledApp {
                app_id: id.into(),
                app_name: "Widget".into(),
                version: "1.0".into(),
                version_source: Default::default(),
                installed_at: 1,
                install_method: method.into(),
                install_scope: None,
                install_path: temp.path().to_string_lossy().into_owned(),
                asset_name: name.into(),
                asset_sha256: String::new(),
                uninstall_command: None,
                icon: None,
                icon_bg: None,
            },
        );
        let file = serve(|_| Reply::ok("unexpected file request")).await;
        let url = format!("{}/{name}", file.base);
        let phase = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let changed = phase.clone();
        let api=serve(move |req|{
            let digest=format!("sha256:{}","a".repeat(64));
            if req.starts_with("POST /graphql") {
                assert!(req.contains("releaseAssets(first:100)") && req.contains("builds"));
                return Reply::ok(serde_json::json!({"data":{"r0":{"isPrivate":false,"latestRelease":{
                    "id":"R1","tagName":"v2.0.0","description":null,"publishedAt":null,
                    "releaseAssets":{"pageInfo":{"hasNextPage":false},"nodes":[{"name":name,"id":"A1","digest":digest}]}
                }}}}).to_string());
            }
            if !req.contains("/repos/acme/builds/releases/latest") { return Reply::status("404 Not Found"); }
            let phase=changed.load(std::sync::atomic::Ordering::SeqCst);
            let assets=if phase==2 {vec![]}else{vec![serde_json::json!({
                "id":if phase==1 {2}else{1}, "node_id":if phase==1 {"A2"}else{"A1"}, "name":name,
                "size":5000000,"browser_download_url":url,"digest":if phase==3 {format!("sha256:{}","b".repeat(64))}else{digest}
            })]};
            Reply::ok(serde_json::json!({"node_id":"R1","tag_name":"v2.0.0","assets":assets}).to_string())
        }).await;
        let sources = DetailSources {
            github_api_base: Some(&api.base),
            forge: None,
        };
        let host = SourcesHost {
            state: &state,
            sources,
            system_tools: false,
        };
        for logged_in in [false, true] {
            phase.store(0, std::sync::atomic::Ordering::SeqCst);
            *state.github_token.lock().unwrap() = logged_in.then(|| "fixture".into());
            let check = |force| {
                crate::services::updates_check::check_for_updates_inner(&state, force, sources)
            };
            let mut report = check(true).await.unwrap();
            assert_eq!(
                report.items.len(),
                1,
                "{method} logged_in={logged_in} report={report:?}"
            );
            let target = report.items.remove(0).release_target.clone().unwrap();
            let cached = check(false)
                .await
                .unwrap()
                .items
                .remove(0)
                .release_target
                .clone()
                .unwrap();
            assert_eq!(target, cached);
            assert_eq!(target.candidates.as_ref().unwrap()[name], "A1");
            assert_eq!(target.digests[name], "a".repeat(64));
            for change in 1..=3 {
                phase.store(change, std::sync::atomic::Ordering::SeqCst);
                let result =
                    download::download_bound(state.events.as_ref(), &host, id, None, Some(&cached))
                        .await;
                assert!(
                    matches!(result, Err(crate::AppError::ReleaseChanged)),
                    "{method} {change} {result:?}"
                );
                assert_eq!(file.hits(), 0);
            }
        }
    }
}

#[tokio::test]
async fn split_default_cannot_switch_to_another_displayed_asset() {
    let temp = yezi_net::test_support::private_tempdir();
    let (state, _, _) = setup_state(temp.path());
    let item = split_fixture();
    let id = item.id.clone();
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let file = serve(|_| Reply::ok("unexpected download")).await;
    let base = file.base.clone();
    let removed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let phase = removed.clone();
    let api=serve(move |req| {
        if !req.contains("/releases/latest"){return Reply::status("404 Not Found");}
        let names=["Cumora-Setup-x64.exe","Cumora-portable-windows-x64.zip"];
        let assets:Vec<_>=names.iter().enumerate().skip(usize::from(phase.load(std::sync::atomic::Ordering::SeqCst))).map(|(n,name)|serde_json::json!({"id":n+1,"name":name,"browser_download_url":format!("{base}/{name}"),"size":6000000})).collect();
        Reply::ok(serde_json::json!({"id":1,"tag_name":"v2","assets":assets}).to_string())
    }).await;
    let sources = DetailSources {
        github_api_base: Some(&api.base),
        forge: None,
    };
    let mut detail =
        crate::repositories::detail_service::resolve_app_detail(&state, sources, &id, true)
            .await
            .unwrap();
    crate::installer::capabilities::for_host(&state)
        .await
        .unwrap()
        .project(&mut detail, win_host());
    crate::release_assets::rank::order_projected_assets(
        &mut detail.releases,
        &detail.core.repo,
        win_host(),
    );
    crate::release_assets::rank::project_default_asset(&mut detail.releases, win_host());
    crate::services::catalog_detail::project_release(&state, &id, &mut detail).unwrap();
    let target = detail.release_target.unwrap();
    assert_eq!(target.assets.as_ref().unwrap().len(), 2);
    assert_eq!(
        target.default_asset.as_deref(),
        Some("Cumora-Setup-x64.exe")
    );
    removed.store(true, std::sync::atomic::Ordering::SeqCst);
    let req = InstallRequest {
        app_id: id,
        release_target: Some(target),
        mode: InstallMode::Install,
        ..Default::default()
    };
    let result = install_or_update_with_sources(None, &state, sources, req, win_host()).await;
    assert!(
        matches!(result, Err(crate::AppError::ReleaseChanged)),
        "{result:?}"
    );
    assert_eq!(file.hits(), 0);
}
