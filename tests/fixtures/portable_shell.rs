// Shared input for the Tauri IPC and GPUI queue lifecycle checks. The only
// server is loopback; the archive's sole executable is built from this fixture.
use std::{fs, io::Write, net::TcpListener, path::Path, process::Command, thread};
use yezi_core::{
    models::AppDetail,
    runtime::CoreRuntime,
    services::{LifecycleAction, UninstallOutcome},
};

pub const APP: &str = "fixture/tool";
pub const INSTALLED: &str = "tool";
pub const ASSET: &str = "tool-linux-x86_64.zip";

pub fn publish(core: &CoreRuntime, root: &Path, version: &str) -> thread::JoinHandle<()> {
    let context = tempfile::tempdir_in(root).unwrap();
    let c = context.path().join("fixture.c");
    let binary = context.path().join("tool");
    let zip = context.path().join("release.zip");
    fs::write(
        &c,
        // Keep the real single-file release above the ordinary 500 KiB asset gate.
        // The read-only table is linked into the ELF; Content-Length and SHA remain truthful.
        format!("#include <stdio.h>\nconst char fixture_help[600*1024] = \"self-contained sample\";\nint main(void) {{puts(\"{version}\");return 0;}}"),
    )
    .unwrap();
    assert!(Command::new("cc")
        .args([&c])
        .arg("-o")
        .arg(&binary)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("python3").args(["-c","import sys,zipfile; z=zipfile.ZipFile(sys.argv[1],'w'); z.write(sys.argv[2],'tool'); z.close()"]).arg(&zip).arg(&binary).status().unwrap().success());
    let bytes = fs::read(zip).unwrap();
    let digest = yezi_core::sha256_digest_hex(&bytes);
    let endpoint = TcpListener::bind("127.0.0.1:0").unwrap();
    let detail: AppDetail = serde_json::from_value(serde_json::json!({
        "id": APP, "name":"Tool","owner":"fixture","repo":"tool","icon":"","icon_bg":"",
        "release":{"repo":APP,"status":"available"},
        "description":"","stars":0,"forks":0,"license":"","latest_version":version,"category":"test",
        "category_name":"test","is_verified":false,"platforms":["linux"],"changelog":"","readme_markdown":"",
        "cached_at":yezi_core::now_secs(),"releases":[{"name":ASSET,"os":"linux","arch":"x86_64",
        "size_bytes":bytes.len(),"sha256":digest,"kind":"portable_zip",
        "download_url":format!("http://{}/{ASSET}",endpoint.local_addr().unwrap())}]
    })).unwrap();
    let downloads = root.join("downloads");
    fs::create_dir_all(&downloads).unwrap();
    let db = core.state.db().unwrap();
    db.set_setting("download_dir", downloads.to_str().unwrap())
        .unwrap();
    db.save_app_detail(APP, &detail).unwrap();

    thread::spawn(move || {
        use std::{
            io::{BufRead, BufReader},
            time::Duration,
        };
        endpoint.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let mut client = loop {
            match endpoint.accept() {
                Ok((client, _)) => break client,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("portable download did not arrive: {e}"),
            }
        };
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut read = BufReader::new(&mut client);
        let mut line = String::new();
        read.read_line(&mut line).unwrap();
        assert!(line.starts_with(&format!("GET /{ASSET} ")), "{line}");
        loop {
            line.clear();
            if read.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        write!(
            client,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        client.write_all(&bytes).unwrap();
    })
}

pub fn version_at(dir: &Path, expected: &str) {
    let result = Command::new(dir.join(INSTALLED))
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        std::str::from_utf8(&result.stdout).unwrap().trim(),
        expected
    );
    assert_eq!(fs::read(dir.join("settings.json")).unwrap(), b"user prefs");
}

pub async fn uninstall_without_backup(core: &CoreRuntime, dir: &Path) {
    let i = core.installer();
    let UninstallOutcome::Confirm { token, .. } =
        i.uninstall_reviewed(APP, None, false).await.unwrap()
    else {
        panic!("missing reviewed uninstall");
    };
    assert!(matches!(
        i.uninstall_reviewed(APP, Some(token), false).await.unwrap(),
        UninstallOutcome::Done { .. }
    ));
    let removed = i
        .uninstall_history_page(0, 25)
        .unwrap()
        .into_iter()
        .find(|row| row.app_id == APP && row.status == "removed")
        .expect("completed portable uninstall");
    assert!(removed.backup.is_none() && !removed.can_restore);
    assert!(!i.has_kept_backups().await.unwrap());
    assert!(i
        .preview_action(removed.id, LifecycleAction::Restore)
        .await
        .is_err());
    assert!(!dir.join(INSTALLED).exists());
    assert_eq!(fs::read(dir.join("settings.json")).unwrap(), b"user prefs");
}
