use super::*;
use std::sync::Mutex;
use ProtocolAction::{Register, Uninstall};
use ReleaseChannel::{Preview, Stable};

#[derive(Default)]
struct State {
    command: Option<String>,
    marker: bool,
    installed: std::collections::HashMap<ReleaseChannel, PathBuf>,
    machine: Option<String>,
    fail_read: bool,
    fail_lookup: bool,
    fail_write: bool,
}

#[derive(Default)]
struct Fake(Mutex<State>);

fn command(exe: &Path) -> String {
    format!(r#""{}" "%1""#, exe.display())
}

impl Registry for Fake {
    fn command(&self, user_only: bool) -> io::Result<Option<String>> {
        let state = self.0.lock().unwrap();
        if state.fail_read {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(state.command.clone().or_else(|| {
            if user_only {
                None
            } else {
                state.machine.clone()
            }
        }))
    }

    fn has_marker(&self) -> io::Result<bool> {
        Ok(self.0.lock().unwrap().marker)
    }

    fn installed(&self, channel: ReleaseChannel) -> io::Result<Option<PathBuf>> {
        let state = self.0.lock().unwrap();
        if state.fail_lookup {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(state.installed.get(&channel).cloned())
    }

    fn apply(&self, change: Change) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        if state.fail_write {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        state.marker = change != Change::Remove;
        match change {
            Change::Assign(path) => state.command = Some(command(&path)),
            Change::Remove => state.command = None,
            Change::RepairMarker => {}
        }
        Ok(())
    }
}

fn binary(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, []).unwrap();
    path
}

#[test]
fn either_install_order_hands_off_to_the_remaining_channel_and_cleans_up_last() {
    for stable_name in ["stable/yezi.exe", "stable/yezi-gpui.exe"] {
        for stable_first in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let lock = tmp.path().join("locks");
            let stable = binary(tmp.path(), stable_name);
            let preview = binary(tmp.path(), "custom dir/yezi-gpui-preview.exe");
            let registry = Fake::default();
            let mut order = [(Stable, &stable), (Preview, &preview)];
            if !stable_first {
                order.reverse();
            }
            for (channel, exe) in order {
                registry
                    .0
                    .lock()
                    .unwrap()
                    .installed
                    .insert(channel, exe.clone());
                reconcile(&lock, &registry, channel, exe, Register).unwrap();
                assert!(registry.has_marker().unwrap());
                assert!(!reconcile(&lock, &registry, channel, exe, Register).unwrap());
            }
            assert_eq!(registry.command(true).unwrap(), Some(command(&stable)));
            assert!(!reconcile(&lock, &registry, Preview, &preview, Uninstall).unwrap());
            registry.0.lock().unwrap().installed.remove(&Stable);
            assert!(reconcile(&lock, &registry, Stable, &stable, Uninstall).unwrap());
            assert_eq!(registry.command(true).unwrap(), Some(command(&preview)));
            assert!(reconcile(&lock, &registry, Preview, &preview, Uninstall).unwrap());
            assert_eq!(registry.command(true).unwrap(), None);
            assert!(!registry.has_marker().unwrap());
        }
    }
}

#[test]
fn installed_stable_takes_over_an_unbundled_preview_with_a_stable_filename() {
    let tmp = tempfile::tempdir().unwrap();
    let preview = binary(tmp.path(), "target/release/yezi-gpui.exe");
    for stable_name in ["YeZi/yezi.exe", "YeZi/yezi-gpui.exe"] {
        let stable = binary(tmp.path(), stable_name);
        let registry = Fake::default();
        let lock = tmp.path().join("locks");
        assert!(reconcile(&lock, &registry, Preview, &preview, Register).unwrap());
        assert!(!reconcile(&lock, &registry, Stable, &stable, Register).unwrap());
        registry
            .0
            .lock()
            .unwrap()
            .installed
            .insert(Stable, stable.clone());
        assert!(reconcile(&lock, &registry, Stable, &stable, Register).unwrap());
        assert!(!reconcile(&lock, &registry, Preview, &preview, Register).unwrap());
        assert_eq!(registry.command(true).unwrap(), Some(command(&stable)));
    }
}

#[test]
fn uninstall_verifies_the_other_binary_and_preserves_reassigned_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let preview = binary(tmp.path(), "yezi-gpui-preview.exe");
    let stable = binary(tmp.path(), "yezi.exe");
    let registry = Fake::default();
    registry.apply(Change::Assign(preview.clone())).unwrap();
    registry
        .0
        .lock()
        .unwrap()
        .installed
        .insert(Stable, stable.clone());
    let remove = || decide(&registry, Preview, &preview, Uninstall);
    registry.0.lock().unwrap().fail_lookup = true;
    assert_eq!(
        remove().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(registry.command(true).unwrap(), Some(command(&preview)));
    registry.0.lock().unwrap().fail_lookup = false;
    assert_eq!(remove().unwrap(), Some(Change::Assign(stable.clone())));
    std::fs::remove_file(&stable).unwrap();
    assert_eq!(remove().unwrap(), Some(Change::Remove));
    std::fs::create_dir(&stable).unwrap();
    assert_eq!(remove().unwrap(), Some(Change::Remove));
    registry.0.lock().unwrap().command = Some("custom launcher".into());
    assert_eq!(remove().unwrap(), None);
}

#[test]
fn repair_keeps_live_stable_and_custom_handlers_but_replaces_dev_and_stale_binaries() {
    let tmp = tempfile::tempdir().unwrap();
    let preview = binary(tmp.path(), "YeZi Preview/yezi-gpui-preview.exe");
    let stable = binary(tmp.path(), "YeZi/yezi.exe");
    let debug = binary(tmp.path(), "target/debug/yezi-gpui.exe");
    let registry = Fake::default();
    let plan = || decide(&registry, Preview, &preview, Register).unwrap();
    registry.0.lock().unwrap().command = Some(command(&stable));
    assert_eq!(plan(), Some(Change::RepairMarker));
    registry.apply(Change::RepairMarker).unwrap();
    assert_eq!(plan(), None);
    registry.0.lock().unwrap().command = Some(command(&debug));
    assert_eq!(plan(), Some(Change::Assign(preview.clone())));
    registry
        .0
        .lock()
        .unwrap()
        .installed
        .insert(Stable, debug.clone());
    assert_eq!(plan(), None);
    std::fs::remove_file(&stable).unwrap();
    registry.0.lock().unwrap().command = Some(command(&stable));
    assert_eq!(plan(), Some(Change::Assign(preview.clone())));
    for custom in [
        format!(r#""{}" --open "%1""#, stable.display()),
        command(&tmp.path().join("custom.exe")),
        r#""yezi.exe" "%1""#.into(),
        r#""\\server\share\yezi.exe" "%1""#.into(),
    ] {
        registry.0.lock().unwrap().command = Some(custom);
        assert_eq!(plan(), None);
    }
    registry.0.lock().unwrap().command = None;
    registry.0.lock().unwrap().machine = Some(command(&preview));
    assert_eq!(
        decide(&registry, Preview, &preview, Uninstall).unwrap(),
        None
    );
}

#[test]
fn failed_queries_and_writes_leave_the_previous_command_and_release_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = tmp.path().join("locks");
    let preview = binary(tmp.path(), "yezi-gpui-preview.exe");
    let stable = binary(tmp.path(), "yezi.exe");
    let registry = Fake::default();
    registry.apply(Change::Assign(preview.clone())).unwrap();
    let sync = || reconcile(&lock, &registry, Stable, &stable, Register);
    registry.0.lock().unwrap().fail_read = true;
    assert_eq!(sync().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    registry.0.lock().unwrap().fail_read = false;
    registry.0.lock().unwrap().fail_write = true;
    assert_eq!(sync().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(registry.command(true).unwrap(), Some(command(&preview)));
    registry.0.lock().unwrap().fail_write = false;
    assert!(sync().unwrap());
    assert_eq!(registry.command(true).unwrap(), Some(command(&stable)));
}

#[test]
fn delayed_preview_reads_only_after_the_stable_writer_releases_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = tmp.path().join("locks");
    let preview = binary(tmp.path(), "yezi-gpui-preview.exe");
    let stable = binary(tmp.path(), "yezi.exe");
    let registry = Fake::default();
    let held = crate::installer::coordination::open_lock(&lock, "yezi-protocol").unwrap();
    held.lock().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            tx.send(reconcile(&lock, &registry, Preview, &preview, Register))
                .unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        registry.apply(Change::Assign(stable.clone())).unwrap();
        drop(held);
        worker.join().unwrap();
        assert!(!rx.recv().unwrap().unwrap());
    });
    assert_eq!(registry.command(true).unwrap(), Some(command(&stable)));
}
