use super::*;
use crate::installer::{managed, TestInstallerHost};
use yezi_model::models::{InstallScope, VersionSource};

fn app(id: &str, program: &Path) -> InstalledApp {
    InstalledApp {
        app_id: id.into(),
        app_name: "Test".into(),
        version: "1".into(),
        version_source: VersionSource::Auto,
        installed_at: 1,
        install_method: "portable_zip".into(),
        install_scope: Some(InstallScope::YeziPortable),
        install_path: program.to_str().unwrap().into(),
        asset_name: "fixture.zip".into(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }
}

#[test]
fn shortcut_intent_precedes_creation_proof_precedes_publication_and_rollback_cleans_link() {
    for committed in [false, true] {
        let dir = yezi_net::test_support::private_tempdir();
        let root = dir.path().to_path_buf();
        let desktop = root.join("Desktop");
        let stage = root.join("stage");
        let target = root.join("app");
        let mut host = TestInstallerHost::new(Database::open(root.join("app.db")).unwrap());
        host.data_dir = Some(root.clone());
        fs::create_dir(&desktop).unwrap();
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("tool.exe"), b"fixture").unwrap();
        let program = target.join("tool.exe");
        let app = app("fixture/tool", &program);
        let link = desktop.join("Test.lnk");
        let publication =
            Publication::new(&host, &app.app_id, 0, true, Some((desktop, "Test".into()))).unwrap();
        let seal = Object::Portable.proof(&stage).unwrap();
        publication
            .begin(
                Proven {
                    kind: Object::Portable,
                    target: &target,
                    new: seal,
                    backup: None,
                    shortcut: publication.shortcut_for(&program),
                },
                |_| Ok(()),
            )
            .unwrap();
        portable::move_directory_without_replacement(&stage, &target).unwrap();
        let generated = root.join("prepared-link");
        let (published, proof) = publication
            .publish_shortcut_with(|destination, entry| {
                assert_eq!((destination, entry), (link.as_path(), program.as_path()));
                let (_, raw) = Database::open(root.join("app.db"))
                    .unwrap()
                    .install_publication_state(&publication.id, &app.app_id)
                    .unwrap()
                    .unwrap();
                let p = decode(&raw).unwrap().shortcut.unwrap();
                assert_eq!(p.path, link);
                assert!(!link.exists() && p.proof.is_none());
                fs::write(&generated, b"fixture shortcut").unwrap();
                let proof = single_file::proof(&generated).unwrap();
                let moved = proof.clone();
                let id = &publication.id;
                let app_id = &app.app_id;
                let root = &root;
                let link = &link;
                let generated = &generated;
                Some((proof, move || {
                    let db = Database::open(root.join("app.db")).unwrap();
                    let (_, raw) = db.install_publication_state(id, app_id).unwrap().unwrap();
                    assert_eq!(
                        decode(&raw).unwrap().shortcut.unwrap().proof.as_deref(),
                        Some(moved.as_str())
                    );
                    assert!(!link.exists());
                    super::super::protected::relocate(generated, link, &moved)
                }))
            })
            .unwrap()
            .unwrap();
        if committed {
            let db = host.db().unwrap();
            db.durable(|| {
                managed::record_installed(&db, &app)?;
                publication.finish(&db, &app, Some((&published, &proof)))
            })
            .unwrap();
            let instance = db.installation(&app.app_id).unwrap();
            let bound: String = db.query_scalar_opt(
                "SELECT proof FROM desktop_shortcuts WHERE installation_id=?1 AND path=?2 AND target=?3",
                params![instance.installation_id, published.to_str().unwrap(), app.install_path],
            ).unwrap().unwrap();
            assert_eq!(bound, proof);
        }
        let guard = host.install_locks().try_acquire(&app.app_id).unwrap();
        reconcile_app(&host, &guard, &app.app_id).unwrap();
        reconcile_app(&host, &guard, &app.app_id).unwrap();
        assert_eq!(published.exists(), committed);
        assert_eq!(program.exists(), committed);
    }
}
