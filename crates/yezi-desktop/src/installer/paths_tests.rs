use super::sanitize_shortcut_name;
use std::path::PathBuf;

#[test]
fn uninstall_display_name_matching_rules() {
    use super::uninstall_display_name_matches as m;
    assert!(m("PicGo", "picgo", "molunerfinn/picgo"));
    assert!(m("PicGo 2.4.0", "PicGo", "x/y"), "DisplayName 整词含应用名");
    assert!(
        m(
            "Microsoft Visual Studio Code (User)",
            "Visual Studio Code",
            "microsoft/vscode"
        ),
        "正向整词边界匹配"
    );
    assert!(
        m("my-tool.app", "Other", "mytoolapp"),
        "去分隔符紧凑全等命中"
    );
    assert!(m("Go", "Go", "golang/go"), "短名精确全等允许");
    assert!(m("Git", "Git", "git-for-windows/git"), "短名精确全等允许");
    assert!(!m("   ", "PicGo", "x/y"), "空 DisplayName 不匹配");
    assert!(!m("Firefox", "PicGo", "molunerfinn/picgo"));
    // 禁止短名或反向子串误匹配无关软件卸载器
    assert!(
        !m("Google Chrome", "Go", "golang/go"),
        "Go 不得子串命中 Google Chrome"
    );
    assert!(
        !m("Logitech G HUB", "Git", "git-for-windows/git"),
        "Git 不得子串命中 Logitech G HUB"
    );
    assert!(
        !m("Git Extensions", "Git", "git-for-windows/git"),
        "短名 Git 不得模糊匹配 Git Extensions"
    );
    assert!(
        !m("PDF Editor", "fd", "sharkdp/fd"),
        "fd 不得匹配 PDF Editor"
    );
    assert!(
        !m("Code", "Visual Studio Code", "microsoft/vscode"),
        "禁止反向子串匹配"
    );
    assert!(
        !m("Mozilla Firefox", "pdf.js", "mozilla/pdf.js"),
        "app_id 的 owner/ 前缀不得参与匹配"
    );
    assert!(
        !m("SuperPicGoPro", "PicGo", "molunerfinn/picgo"),
        "非词边界子串不得匹配"
    );
}

#[test]
fn uninstaller_prefers_install_path_over_display_name() {
    let candidates = vec![
        super::RegUninstallCandidate {
            display_name: "Google Chrome".to_string(),
            install_location: Some(r"C:\Program Files\Google\Chrome\Application".to_string()),
            display_icon: None,
            uninstall_string: r#""C:\Program Files\Google\Chrome\setup.exe" --uninstall"#
                .to_string(),
        },
        super::RegUninstallCandidate {
            display_name: "Go Programming Language amd64 go1.22".to_string(),
            install_location: Some(r"C:\Program Files\Go\bin".to_string()),
            display_icon: Some(r"C:\Program Files\Go\bin\go.exe".to_string()),
            uninstall_string: r#"MsiExec.exe /X{GO-GUID}"#.to_string(),
        },
    ];
    // 短名 Go 即使 DisplayName 带版本号，也能通过 install_path 精准锚定，绝不误选 Chrome
    assert_eq!(
        super::select_uninstaller_from_candidates(
            &candidates,
            "Go",
            "golang/go",
            r"C:\Program Files\Go\bin\go.exe",
        )
        .as_deref(),
        Some("MsiExec.exe /X{GO-GUID}")
    );
}

#[test]
fn an_extended_length_program_path_still_finds_its_registered_uninstaller() {
    // An NSIS per-user registration names the program in DisplayIcon only.
    let candidates = vec![super::RegUninstallCandidate {
        display_name: "Orca".to_string(),
        install_location: None,
        display_icon: Some(r"C:\Users\me\AppData\Local\Programs\orca\Orca.exe,0".to_string()),
        uninstall_string:
            r#""C:\Users\me\AppData\Local\Programs\orca\Uninstall Orca.exe" /currentuser"#
                .to_string(),
    }];
    let expected =
        Some(r#""C:\Users\me\AppData\Local\Programs\orca\Uninstall Orca.exe" /currentuser"#);
    for path in [
        r"C:\Users\me\AppData\Local\Programs\orca\Orca.exe",
        r"\\?\C:\Users\me\AppData\Local\Programs\orca\Orca.exe",
    ] {
        assert_eq!(
            super::select_uninstaller_from_candidates(&candidates, "Orca", "stablyai/orca", path)
                .as_deref(),
            expected,
            "{path}"
        );
    }
    for network in [r"\\?\UNC\server\share\Orca.exe", r"\\server\share\Orca.exe"] {
        assert_eq!(super::product_path(network), None, "{network}");
    }
}

#[test]
fn uninstaller_matches_exact_executable_and_uninstaller_parent_but_ignores_system_roots() {
    let candidates = vec![
        super::RegUninstallCandidate {
            display_name: "Unrelated MSI App".to_string(),
            install_location: Some(r"C:\Program Files".to_string()),
            display_icon: Some(r"C:\Windows\System32\msiexec.exe,0".to_string()),
            uninstall_string: r#"C:\Windows\System32\msiexec.exe /X{BAD}"#.to_string(),
        },
        super::RegUninstallCandidate {
            display_name: "Git version 2.45.0".to_string(),
            install_location: None,
            display_icon: Some(r#""C:\Program Files\Git\git.exe",0"#.to_string()),
            uninstall_string: r#""C:\Program Files\Git\unins000.exe" /SILENT"#.to_string(),
        },
    ];
    assert_eq!(
        super::select_uninstaller_from_candidates(
            &candidates,
            "Git",
            "git-for-windows/git",
            r"C:\Program Files\Git\git.exe",
        )
        .as_deref(),
        Some(r#""C:\Program Files\Git\unins000.exe" /SILENT"#)
    );
    // 未知路径不得命中 C:\Program Files 或 C:\Windows\System32 这类公共根目录
    assert_eq!(
        super::select_uninstaller_from_candidates(
            &candidates,
            "Other",
            "org/other",
            r"C:\Program Files\OtherApp\other.exe",
        ),
        None
    );
}

#[cfg(target_os = "windows")]
#[test]
fn find_desktop_shortcut_sanitizes_and_blocks_traversal() {
    let base = tempfile::tempdir().unwrap();
    let desktop = base.path().join("Desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    // 桌面外存在一个目标文件，绝不能通过 `..` 路径穿越命中
    let outside = base.path().join("secret.lnk");
    std::fs::write(&outside, b"outside").unwrap();
    assert_eq!(
        super::find_desktop_shortcut_in(&desktop, r"..\secret", "owner/secret"),
        None
    );

    // 便携版旧命名 sanitize_shortcut_name(app_id)（剥离 `/`）应可被安全找到
    let portable_lnk = desktop.join("molunerfinnpicgo.lnk");
    std::fs::write(&portable_lnk, b"lnk").unwrap();
    let found = super::find_desktop_shortcut_in(&desktop, "PicGo", "molunerfinn/picgo")
        .expect("should find sanitized app_id shortcut");
    assert_eq!(found, portable_lnk.canonicalize().unwrap());

    // 若同时存在 app_name 快捷方式则优先命中 app_name
    let named_lnk = desktop.join("PicGo.lnk");
    std::fs::write(&named_lnk, b"lnk").unwrap();
    let found2 = super::find_desktop_shortcut_in(&desktop, "PicGo", "molunerfinn/picgo")
        .expect("should prefer sanitized app_name shortcut");
    assert_eq!(found2, named_lnk.canonicalize().unwrap());
}

#[cfg(target_os = "windows")]
#[test]
fn uninstaller_lookup_reuses_pre_enumerated_registry() {
    use yezi_scanner::ScannedRawApp;
    let entries = vec![
        ScannedRawApp {
            display_name: "PicGo 2.4.0".to_string(),
            uninstall_string: Some("  ".to_string()),
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "PicGo".to_string(),
            install_location: Some(r"C:\Apps\PicGo".into()),
            display_icon: Some(r"C:\Apps\PicGo\PicGo.exe".into()),
            uninstall_string: Some(r#" "C:\Apps\PicGo\Uninstall PicGo.exe" /S "#.to_string()),
            ..Default::default()
        },
    ];
    assert_eq!(
        super::resolve_uninstaller_command_in(
            "PicGo",
            "molunerfinn/picgo",
            r"C:\Apps\PicGo\PicGo.exe",
            None,
            Some(&entries),
        )
        .as_deref(),
        Some(r#""C:\Apps\PicGo\Uninstall PicGo.exe" /S"#)
    );
}

#[test]
fn shortcut_script_never_embeds_external_strings() {
    let exe = PathBuf::from("C:\\Apps\\evil\u{2019};calc;\u{2018}'x\\a.exe");
    let name = "Name\u{2019});Remove-Item C:\\ -Recurse;(\u{2018}";
    let (argv, envs) = super::shortcut_powershell_invocation(name, &exe);
    assert_eq!(argv.last().copied(), Some(super::SHORTCUT_PS_SCRIPT));
    for arg in &argv {
        assert!(!arg.contains("evil") && !arg.contains("Remove-Item"));
    }
    let get = |k: &str| envs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
    assert_eq!(get("YEZI_LNK_TARGET"), Some(exe.as_os_str().to_os_string()));
    assert_eq!(
        get("YEZI_LNK_WORKDIR"),
        Some(exe.parent().unwrap().as_os_str().to_os_string())
    );
    assert_eq!(
        get("YEZI_LNK_NAME"),
        Some(sanitize_shortcut_name(name).into())
    );
}

#[test]
fn strips_windows_reserved_filename_chars() {
    // 创建/删除两侧共用字符集：分隔符与 Windows 非法文件名字符全部剥离，
    // `..\` 形态的穿越名随之退化为 Desktop 内的普通文件名。
    assert_eq!(sanitize_shortcut_name(r"foo\..\..\bar"), "foo....bar");
    assert_eq!(sanitize_shortcut_name("a/b:c*d?e\"f<g>h|i"), "abcdefghi");
    assert_eq!(
        sanitize_shortcut_name("  Visual Studio Code  "),
        "Visual Studio Code"
    );
}

#[test]
fn empty_after_sanitize_falls_back_to_app() {
    assert_eq!(sanitize_shortcut_name(""), "App");
    assert_eq!(sanitize_shortcut_name("\\\\/:*?"), "App");
}

#[cfg(target_os = "windows")]
#[test]
fn start_menu_lookup_rejects_traversal_and_absolute_app_names() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().to_owned();
    for app_name in [r"..\..\Windows\System32", r"C:\Windows\System32"] {
        let sdir = base.join(super::sanitize_shortcut_name(app_name));
        assert!(
            sdir.starts_with(&base),
            "{app_name} 不得逃出程序组目录: {:?}",
            sdir
        );
        assert_eq!(sdir.parent(), Some(base.as_path()));
        assert_eq!(
            super::resolve_uninstaller_command_in(app_name, "demo/fixture", "", None, Some(&[])),
            None
        );
    }
}

#[test]
fn conflicting_registration_vetoes_name_and_other_matching_fields() {
    use super::{select_uninstaller_from_candidates as select, RegUninstallCandidate};
    let path = r"C:\Apps\Tool\tool.exe";
    let good = RegUninstallCandidate {
        display_name: "Tool".into(),
        install_location: Some(r"C:\Apps\Tool".into()),
        display_icon: Some(path.into()),
        uninstall_string: r#""C:\Apps\Tool\uninstaller.exe""#.into(),
    };
    assert!(select(std::slice::from_ref(&good), "Tool", "test/tool", path).is_some());
    let mut other = good.clone();
    other.install_location = Some(r"D:\Other\tool".into());
    assert_eq!(select(&[other], "Tool", "test/tool", path), None);
    // The same command in two registry views is one uninstaller.
    assert!(select(&[good.clone(), good.clone()], "Tool", "test/tool", path).is_some());
    let mut different = good.clone();
    different.uninstall_string = r#""C:\Apps\Tool\other-uninstaller.exe""#.into();
    assert_eq!(
        select(&[good.clone(), different], "Tool", "test/tool", path),
        None
    );
}

#[test]
fn a_same_name_sibling_uninstaller_under_shared_vendor_root_is_not_authorized() {
    use super::{select_uninstaller_from_candidates as select, RegUninstallCandidate};
    let main = r"C:\Apps\Vendor\Tool\tool.exe";
    let sibling = RegUninstallCandidate {
        display_name: "Tool".into(),
        install_location: Some(r"C:\Apps\Vendor".into()),
        display_icon: Some(main.into()),
        uninstall_string: r#""C:\Apps\Vendor\Tool Enterprise\unins000.exe" /S"#.into(),
    };
    assert_eq!(select(&[sibling], "Tool", "test/tool", main), None);
}

#[test]
fn a_registration_without_exact_main_executable_is_not_authorized() {
    use super::{select_uninstaller_from_candidates as select, RegUninstallCandidate};
    let main = r"C:\Apps\Vendor\Tool\tool.exe";
    let sibling = RegUninstallCandidate {
        display_name: "Tool".into(),
        install_location: Some(r"C:\Apps\Vendor\Tool".into()),
        display_icon: Some(r"C:\Apps\Vendor\Tool\Enterprise.ico".into()),
        uninstall_string: r#""C:\Apps\Vendor\Tool\unins002.exe" /S"#.into(),
    };
    assert_eq!(select(&[sibling], "Tool", "test/tool", main), None);
}

#[test]
fn ownership_unknown_during_failed_enumeration_is_not_negative_evidence() {
    use super::{windows_ownership, RegUninstallCandidate};
    use std::io::{Error, ErrorKind};
    let path = r"C:\Apps\Vendor\Tool\tool.exe";
    assert!(matches!(
        windows_ownership(Err(Error::from(ErrorKind::PermissionDenied)), path),
        Some(None)
    ));
    assert!(windows_ownership(Ok(vec![]), path).is_none());
    let uncertain = RegUninstallCandidate {
        display_name: "Another Product".into(),
        install_location: Some(r"C:\Apps\Vendor".into()),
        display_icon: None,
        uninstall_string: String::new(),
    };
    assert!(matches!(
        windows_ownership(Ok(vec![uncertain]), path),
        Some(None)
    ));
}

#[test]
fn another_registration_claiming_the_exact_main_object_blocks_execution() {
    use super::{select_uninstaller_from_candidates as select, RegUninstallCandidate};
    let path = r"C:\Apps\Vendor\Tool\tool.exe";
    let exact = RegUninstallCandidate {
        display_name: "Tool".into(),
        install_location: Some(r"C:\Apps\Vendor\Tool".into()),
        display_icon: Some(path.into()),
        uninstall_string: r#""C:\Apps\Vendor\Tool\unins000.exe" /S"#.into(),
    };
    let contradicted = RegUninstallCandidate {
        display_name: "Other product".into(),
        install_location: Some(r"C:\Apps\Other".into()),
        display_icon: Some(path.into()),
        uninstall_string: String::new(),
    };
    assert!(select(std::slice::from_ref(&exact), "Tool", "test/tool", path).is_some());
    assert!(select(&[exact, contradicted], "Tool", "test/tool", path).is_none());
}

#[test]
fn official_win32_removal_resolves_the_exact_product_and_registry_view() {
    use super::{RegUninstallCandidate, Registration};
    use yezi_model::models::{InstallScope, InstalledApp, VersionSource};
    const USER: &str = "{8a083f55-6445-4776-9f34-7f91e1a65452}";
    const MACHINE_X64: &str = "{d968035b-f111-41bd-a8b4-6e46801a694f}";
    const MACHINE_X86: &str = "{81933316-2b4e-4178-b469-f2f6930fcbbe}";
    // Three actual, separate fixture rows for the HKCU shared hive and the
    // two HKLM views. User is listed last on purpose; names never select it.
    let entries = [
        (true, 0x0100, r"C:\Program Files\Fixture", MACHINE_X64),
        (true, 0x0200, r"C:\Program Files (x86)\Fixture", MACHINE_X86),
        (
            false,
            0x0100,
            r"C:\Users\Fixture\AppData\Local\Programs\Fixture",
            USER,
        ),
    ];
    let row = |(machine, view, dir, key): (bool, u32, &str, &str), code: &str| {
        let cmd = format!("msiexec.exe /x {code}");
        Registration {
            machine,
            view,
            key: format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{key}"),
            executable_binding_ok: Registration::command_is_bound(key, &cmd),
            candidate: RegUninstallCandidate {
                display_name: "Fixture".into(),
                display_icon: Some(format!(r"{dir}\Fixture.exe")),
                install_location: Some(dir.into()),
                uninstall_string: cmd,
            },
        }
    };
    let all = || entries.into_iter().map(|e| row(e, e.3)).collect::<Vec<_>>();
    for (machine, view, dir, key) in entries {
        let app = InstalledApp {
            app_id: "fixture/product".into(),
            app_name: "Fixture".into(),
            version: "2.0".into(),
            version_source: VersionSource::Auto,
            installed_at: 0,
            install_method: "msi".into(),
            install_path: format!(r"{dir}\Fixture.exe"),
            install_scope: Some(InstallScope::SystemInstaller),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };
        let target = Registration::for_app(all(), &app).unwrap();
        assert_eq!(
            (target.machine, target.view, target.key.rsplit('\\').next()),
            (machine, view, Some(key))
        );
        assert_eq!(target.command(), format!("msiexec.exe /x {key}"));
        // The same ProductCode registered under another scope or view does not
        // block removal: the registration pointing at this path is chosen.
        let code = key.to_ascii_uppercase();
        for other in entries
            .into_iter()
            .filter(|o| (o.0, o.1) != (machine, view))
        {
            for duplicate_cmd in [
                format!("msiexec.exe /x {key}"),
                format!("MsiExec.EXE /X{code}"),
                format!("MSIEXEC /x {code}"),
                String::new(),
            ] {
                let mut shared = all();
                shared.retain(|r| r.key.rsplit('\\').next() == Some(key));
                let mut duplicate = row((other.0, other.1, other.2, &code), key);
                duplicate.candidate.uninstall_string = duplicate_cmd;
                duplicate.executable_binding_ok =
                    Registration::command_is_bound(&code, &duplicate.candidate.uninstall_string);
                shared.push(duplicate);
                let target = Registration::for_app(shared, &app).unwrap();
                assert_eq!((target.machine, target.view), (machine, view));
            }
        }
        let wrong = if machine { USER } else { MACHINE_X86 };
        assert!(matches!(
            Registration::for_app(vec![row((machine, view, dir, key), wrong)], &app),
            Err(super::RegistrationError::Contradictory(_))
        ));
    }
}
