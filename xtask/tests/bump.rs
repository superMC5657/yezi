use serde::Deserialize;
use std::{collections::BTreeMap, fs, process::Command};

#[derive(Deserialize)]
struct Fixture {
    version: String,
    other: String,
    files: BTreeMap<String, String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    args: Vec<String>,
    current: Option<String>,
    package: Option<String>,
    expected: Option<String>,
}

#[test]
fn bump_cli_synchronizes_only_workspace_versions() {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../tests/fixtures/bump-version.json")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for eol in ["\n", "\r\n"] {
        for Case {
            args,
            current,
            package,
            expected,
        } in &fixture.cases
        {
            let current = current.as_deref().unwrap_or(&fixture.version);
            let render = |text: &str, next: Option<&str>| {
                text.replace("{version}", next.unwrap_or(current))
                    .replace("{package}", next.or(package.as_deref()).unwrap_or(current))
                    .replace("{other}", next.unwrap_or(&fixture.other))
                    .replace('\n', eol)
            };
            for (file, text) in &fixture.files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, render(text, None)).unwrap();
            }
            let run = |flags: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_xtask"))
                    .current_dir(root)
                    .env("CARGO_MANIFEST_DIR", root.join("xtask"))
                    .arg("bump")
                    .args(args)
                    .args(flags)
                    .output()
                    .unwrap()
            };
            let check = |next| {
                for (file, text) in &fixture.files {
                    assert_eq!(
                        fs::read_to_string(root.join(file)).unwrap(),
                        render(text, next),
                        "{args:?} {file}"
                    );
                }
            };
            if let Some(next) = expected {
                let preview = run(&["--dry-run"]);
                assert!(preview.status.success(), "{preview:?}");
                assert!(String::from_utf8_lossy(&preview.stdout).contains(&format!("-> {next}")));
                check(None);
            }
            let result = run(&[]);
            assert_eq!(
                result.status.success(),
                expected.is_some(),
                "{args:?} {result:?}"
            );
            check(expected.as_deref());
        }
    }
}
