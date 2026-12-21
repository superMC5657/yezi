//! A slow proof doubles as a deterministic scheduling probe: a separate
//! Tokio task has to answer while the real file proof is still in progress.
use super::{
    engine::{InstallEngine, InstallRequest},
    leftovers::Outcome,
    InstallMode, InstallerHost, TestInstallerHost,
};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use yezi_net::test_support::{serve, Reply};

type Observations = Arc<Mutex<Vec<(bool, Duration)>>>;
struct Probe(
    tokio::sync::mpsc::UnboundedSender<mpsc::Sender<()>>,
    Observations,
);
fn probes() -> &'static Mutex<HashMap<PathBuf, Probe>> {
    static PROBES: OnceLock<Mutex<HashMap<PathBuf, Probe>>> = OnceLock::new();
    PROBES.get_or_init(Default::default)
}

pub(super) struct ProofObservation {
    heartbeat: bool,
    digest_start: Instant,
    results: Observations,
}
impl Drop for ProofObservation {
    fn drop(&mut self) {
        self.results
            .lock()
            .unwrap()
            .push((self.heartbeat, self.digest_start.elapsed()));
    }
}
pub(super) fn observe_proof(path: &Path) -> Option<ProofObservation> {
    let (probe, results) = {
        let guard = probes().lock().unwrap();
        let Probe(sender, results) = guard.get(path)?;
        (sender.clone(), results.clone())
    };
    let (acknowledge, heartbeat) = mpsc::channel();
    probe.send(acknowledge).ok()?;
    Some(ProofObservation {
        heartbeat: heartbeat.recv_timeout(Duration::from_millis(200)).is_ok(),
        digest_start: Instant::now(),
        results,
    })
}

struct Registered(PathBuf);
impl Drop for Registered {
    fn drop(&mut self) {
        probes().lock().unwrap().remove(&self.0);
    }
}

const APP: &str = "fixture/slowproof";
async fn install(
    host: &TestInstallerHost,
    version: &str,
    mode: InstallMode,
    portable_tree: bool,
) -> yezi_model::models::InstalledApp {
    let target = super::local_target_host();
    let arch = target.arch.as_str();
    let (bytes, kind, suffix) = if portable_tree {
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        archive
            .start_file("SlowProof", options.unix_permissions(0o755))
            .unwrap();
        archive.write_all(&fs::read("/bin/true").unwrap()).unwrap();
        for branch in 0..32 {
            archive
                .start_file(format!("resources/{branch}/version.txt"), options)
                .unwrap();
            archive.write_all(version.as_bytes()).unwrap();
        }
        archive.start_file("resources/0/data.bin", options).unwrap();
        archive.write_all(&vec![0x49; 8 * 1024 * 1024]).unwrap();
        (
            archive.finish().unwrap().into_inner(),
            "portable_zip",
            "zip",
        )
    } else {
        let mut bytes =
            super::platform::linux::image_fixture(u8::from(mode == InstallMode::Update));
        bytes.resize(52 * 1024 * 1024, 0x42);
        (bytes, "appimage", "AppImage")
    };
    let len = bytes.len();
    let sha = yezi_model::sha256_digest_hex(&bytes);
    let server = serve(move |_| Reply::ok(bytes.clone())).await;
    let detail = serde_json::from_value(serde_json::json!({
        "id": APP, "name": "SlowProof", "owner": "fixture", "repo": "slowproof",
        "icon": "", "icon_bg": "", "description": "", "category": "", "category_name": "",
        "license": "", "stars": 0, "forks": 0, "latest_version": version,
        "is_verified": false, "platforms": ["linux"], "readme_markdown": "", "changelog": "",
        "releases": [{
            "name": format!("SlowProof-{version}-linux-{arch}.{suffix}"), "size_bytes": len,
            "os": "linux", "arch": arch, "kind": kind,
            "download_url": format!("{}/image", server.base), "sha256": sha,
        }]
    }))
    .unwrap();
    host.db().unwrap().save_app_detail(APP, &detail).unwrap();
    InstallEngine::install_or_update_with_env(
        None,
        host,
        InstallRequest {
            app_id: APP.into(),
            mode,
            ..Default::default()
        },
        target,
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn install_and_uninstall_hash_probes_leave_single_thread_tokio_responsive() {
    exercise_install_and_uninstall(false).await;
}

#[tokio::test(flavor = "current_thread")]
async fn portable_directory_proof_keeps_tokio_responsive() {
    exercise_install_and_uninstall(true).await;
}

async fn exercise_install_and_uninstall(portable_tree: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut host =
        TestInstallerHost::new(yezi_db::Database::open(root.join("install.db")).unwrap());
    host.data_dir = Some(root.clone());
    let portable = root.join("portable");
    fs::create_dir(&portable).unwrap();
    host.db()
        .unwrap()
        .set_setting("portable_dir", portable.to_str().unwrap())
        .unwrap();

    let v1 = install(&host, "1.0.0", InstallMode::Install, portable_tree).await;
    let path = PathBuf::from(v1.install_path);
    assert!(path.is_file());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<mpsc::Sender<()>>();
    let heartbeat = tokio::spawn(async move {
        while let Some(ack) = rx.recv().await {
            let _ = ack.send(());
        }
    });
    let results: Observations = Arc::default();
    let proof_path = if portable_tree {
        path.parent().unwrap().join("resources/0/data.bin")
    } else {
        path.clone()
    };
    probes()
        .lock()
        .unwrap()
        .insert(proof_path.clone(), Probe(tx, results.clone()));
    let _fixture = Registered(proof_path);

    let v2 = install(&host, "2.0.0", InstallMode::Update, portable_tree).await;
    assert_eq!(v2.version, "2.0.0");
    assert_eq!(Path::new(&v2.install_path), path);
    let during_install = std::mem::take(&mut *results.lock().unwrap());

    let preview = InstallEngine::uninstall_reviewed(&host, APP, None, false)
        .await
        .unwrap();
    let Outcome::Confirm { token, .. } = preview else {
        panic!("uninstall still requires preview")
    };
    assert!(path.is_file(), "preview must be read-only");
    let removed = InstallEngine::uninstall_reviewed(&host, APP, Some(token), false)
        .await
        .unwrap();
    assert!(matches!(removed, Outcome::Done { .. }));
    assert!(!path.exists());
    assert!(host
        .db()
        .unwrap()
        .get_managed_record(APP)
        .unwrap()
        .is_none());
    let during_uninstall = std::mem::take(&mut *results.lock().unwrap());
    heartbeat.abort();

    let fixture = if portable_tree {
        "32-directory portable ZIP / 8 MiB resource"
    } else {
        "52 MiB AppImage"
    };
    eprintln!("{fixture}; install proofs (heartbeat responded, elapsed): {during_install:?}");
    eprintln!("{fixture}; uninstall proofs (heartbeat responded, elapsed): {during_uninstall:?}");
    assert!(!during_install.is_empty());
    // Portable directory uninstall validates via `Files::listed` without
    // re-hashing every file; AppImage uninstall still hashes the binary off-thread.
    if !portable_tree {
        assert!(!during_uninstall.is_empty());
    }
    assert!(during_install
        .iter()
        .chain(&during_uninstall)
        .all(|(answered, _)| *answered));
}
