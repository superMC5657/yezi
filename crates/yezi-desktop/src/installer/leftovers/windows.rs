use super::{InstallerHost, Outcome, Report};
use crate::installer::run_blocking;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    time::Instant,
};
use winreg::{enums::*, RegKey};
use yezi_model::models::InstalledApp;

pub(in crate::installer) struct Plan {
    id: String,
    name: String,
    exe: PathBuf,
    created: Instant,
    entries: Vec<(Target, [u8; 32])>,
}

#[derive(Debug)]
enum Target {
    Directory(PathBuf),
    Registry { machine: bool, key: String },
}

fn valid_name(name: &str) -> bool {
    (4..=100).contains(&name.len())
        && name.trim() == name
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-+".contains(c))
        && name.chars().next().is_some_and(char::is_alphanumeric)
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "microsoft"
                | "windows"
                | "google"
                | "mozilla"
                | "apple"
                | "adobe"
                | "intel"
                | "nvidia"
                | "packages"
                | "programs"
                | "temp"
                | "cache"
                | "data"
                | "logs"
                | "common"
                | "shared"
                | "classes"
                | "policies"
                | "clients"
                | "software"
                | "wow6432node"
                | "yezi"
                | "electron"
                | "python"
                | "node"
                | "java"
                | "developer"
                | "application data"
                | "package cache"
                | "system"
                | "drivers"
                | "default"
                | "public"
                | "vendor"
        )
}

fn candidates(name: &str, exe: &Path) -> Vec<Target> {
    if !valid_name(name)
        || !exe.is_absolute()
        || exe.try_exists().unwrap_or(true)
        || !exe
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || !exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    {
        return vec![];
    }
    let mut targets = Vec::new();
    for root in [
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(base) = std::env::var_os(root).map(PathBuf::from) {
            let dir = base.join(name);
            if !root.starts_with("ProgramFiles") || exe.parent() == Some(dir.as_path()) {
                targets.push(Target::Directory(dir));
            }
            let programs = base.join("Programs").join(name);
            if root == "LOCALAPPDATA" && exe.parent() == Some(programs.as_path()) {
                targets.push(Target::Directory(programs))
            }
        }
    }
    for machine in [false, true] {
        for prefix in [r"Software", r"Software\WOW6432Node"] {
            targets.push(Target::Registry {
                machine,
                key: format!(r"{prefix}\{name}"),
            })
        }
    }
    targets
}

fn check_node(depth: usize, budget: &mut usize) -> io::Result<()> {
    if depth > 32 || *budget == 0 {
        return Err(io::Error::other("超出扫描限制"));
    }
    *budget -= 1;
    Ok(())
}

fn file_tree(path: &Path, hash: &mut Sha256, depth: usize, budget: &mut usize) -> io::Result<()> {
    check_node(depth, budget)?;
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & 0x400 != 0 || (depth == 0 && !meta.is_dir()) {
        return Err(io::Error::other("跳过重解析点或非目录"));
    }
    if !meta.is_dir()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err(io::Error::other("包含其他可执行文件，已跳过"));
    }
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(meta.creation_time().to_le_bytes());
    hash.update(meta.last_write_time().to_le_bytes());
    hash.update(meta.file_size().to_le_bytes());
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            file_tree(&entry?.path(), hash, depth + 1, budget)?;
        }
    }
    Ok(())
}

fn registry_tree(
    key: &RegKey,
    hash: &mut Sha256,
    depth: usize,
    budget: &mut usize,
) -> io::Result<()> {
    check_node(depth, budget)?;
    for item in key.enum_values() {
        let (name, value) = item?;
        check_node(depth, budget)?;
        if value.vtype == REG_LINK {
            return Err(io::Error::other("跳过注册表链接"));
        }
        hash.update(name.as_bytes());
        hash.update((value.vtype as u32).to_le_bytes());
        hash.update(value.bytes);
    }
    for child in key.enum_keys() {
        let name = child?;
        hash.update(name.as_bytes());
        registry_tree(
            &key.open_subkey_with_options_flags(name, REG_OPTION_OPEN_LINK, KEY_READ)?,
            hash,
            depth + 1,
            budget,
        )?;
    }
    Ok(())
}

fn root(machine: bool) -> RegKey {
    RegKey::predef(if machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    })
}

impl Target {
    fn label(&self) -> String {
        match self {
            Self::Directory(p) => p.display().to_string(),
            Self::Registry { machine, key } => {
                format!(r"{}\{key}", if *machine { "HKLM" } else { "HKCU" })
            }
        }
    }

    fn fingerprint(&self) -> io::Result<[u8; 32]> {
        let mut hash = Sha256::new();
        match self {
            Self::Directory(path) => {
                if !path.is_absolute() || path.to_string_lossy().starts_with(r"\\") {
                    return Err(io::Error::other("仅支持本地目录"));
                }
                for parent in path.ancestors().skip(1) {
                    if fs::symlink_metadata(parent)?.file_attributes() & 0x400 != 0 {
                        return Err(io::Error::other("跳过重解析点"));
                    }
                }
                file_tree(path, &mut hash, 0, &mut 50000)?;
            }
            Self::Registry { machine, key } => {
                let k = root(*machine).open_subkey_with_options_flags(
                    key,
                    REG_OPTION_OPEN_LINK,
                    KEY_READ,
                )?;
                registry_tree(&k, &mut hash, 0, &mut 5000)?;
            }
        }
        Ok(hash.finalize().into())
    }

    fn clean(&self, expected: &[u8; 32], report: &mut Report) -> io::Result<()> {
        let dir = PathBuf::from(
            std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("LOCALAPPDATA"))?,
        )
        .join("YeZi")
        .join("RegistryBackups");
        self.clean_with_backup(expected, report, &dir)
    }

    fn clean_with_backup(
        &self,
        expected: &[u8; 32],
        report: &mut Report,
        dir: &Path,
    ) -> io::Result<()> {
        let validate = || {
            if self.fingerprint()? == *expected {
                Ok(())
            } else {
                Err(io::Error::other("内容已变化，已跳过"))
            }
        };
        validate()?;
        match self {
            Self::Directory(path) => recycle(path),
            Self::Registry { machine, key } => {
                fs::create_dir_all(dir)?;
                let backup = dir.join(format!(
                    "{}-{}.reg",
                    key.rsplit('\\').next().unwrap(),
                    random_id()?
                ));
                let tool = PathBuf::from(
                    std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("SystemRoot"))?,
                )
                .join("System32/reg.exe");
                let status = std::process::Command::new(tool)
                    .arg("export")
                    .arg(self.label())
                    .arg(&backup)
                    .creation_flags(0x08000000)
                    .status()?;
                if !status.success() || fs::metadata(&backup)?.len() == 0 {
                    return Err(io::Error::other("注册表备份失败"));
                }
                report.backups.push(backup.display().to_string());
                validate()?;
                root(*machine).delete_subkey_all(key)
            }
        }
    }
}

fn recycle(path: &Path) -> io::Result<()> {
    use ::windows::{
        core::HSTRING,
        Win32::{System::Com::*, UI::Shell::*},
    };
    fn perform(path: &Path) -> ::windows::core::Result<bool> {
        // The shell objects are used and dropped on the same STA thread.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOF_ALLOWUNDO
                    | FOF_NORECURSEREPARSE
                    | FOF_NO_CONNECTED_ELEMENTS
                    | FOF_WANTNUKEWARNING,
            )?;
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
            op.DeleteItem(&item, None)?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(io::Error::other)?
    };
    let result = perform(path);
    unsafe { CoUninitialize() };
    if !result.map_err(io::Error::other)? || path.try_exists()? {
        return Err(io::Error::other("未移入回收站"));
    }
    Ok(())
}

fn random_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(hex::encode(bytes))
}

fn collect(app: InstalledApp) -> (Plan, Vec<String>) {
    let mut entries = vec![];
    let mut errors = vec![];
    let exe = PathBuf::from(app.install_path.trim_matches('"'));
    for target in candidates(app.app_name.trim(), &exe) {
        match target.fingerprint() {
            Ok(hash) => entries.push((target, hash)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => errors.push(format!("{}: {e}", target.label())),
        }
    }
    (
        Plan {
            id: app.app_id,
            name: app.app_name,
            exe,
            created: Instant::now(),
            entries,
        },
        errors,
    )
}

pub(in crate::installer) async fn scan(state: &dyn InstallerHost, app: InstalledApp) -> Outcome {
    let failure = |warning| Outcome::Done {
        token: String::new(),
        items: vec![],
        warning: Some(warning),
    };
    let (plan, errors) = match run_blocking(move || collect(app)).await {
        Ok(v) => v,
        Err(e) => return failure(e.to_string()),
    };
    let warning = (!errors.is_empty()).then(|| errors.join("\n"));
    let items: Vec<_> = plan
        .entries
        .iter()
        .map(|(target, _)| target.label())
        .collect();
    let mut token = String::new();
    if !items.is_empty() {
        token = match random_id() {
            Ok(id) => id,
            Err(e) => return failure(e.to_string()),
        };
        let mut pending = state
            .install_locks()
            .leftovers
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        pending.retain(|_, p| p.created.elapsed().as_secs() < 600 && p.id != plan.id);
        pending.insert(token.clone(), plan);
    }
    Outcome::Done {
        token,
        items,
        warning,
    }
}

pub(super) async fn clean(
    state: &dyn InstallerHost,
    token: String,
    mut selected: Vec<usize>,
) -> crate::AppResult<Report> {
    let plan = state
        .install_locks()
        .leftovers
        .pending
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&token)
        .ok_or("清理请求已失效")?;
    selected.sort_unstable();
    selected.dedup();
    if plan.created.elapsed().as_secs() >= 600
        || selected.is_empty()
        || selected.iter().any(|&i| i >= plan.entries.len())
    {
        return Err("清理请求已过期或选择无效".into());
    }
    let _lock = state.install_locks().try_acquire(&plan.id)?;
    if state
        .db()?
        .get_installed_apps()?
        .iter()
        .any(|a| a.app_id == plan.id || a.app_name.eq_ignore_ascii_case(&plan.name))
    {
        return Err("该应用或同名应用仍在管理列表中，已停止清理".into());
    }
    run_blocking(move || {
        let mut report = Report::default();
        for index in selected {
            let (target, hash) = &plan.entries[index];
            if plan.exe.try_exists().unwrap_or(true) {
                report
                    .failed
                    .push(format!("{}: 主程序仍存在或无法核实", target.label()));
                continue;
            }
            match target.clean(hash, &mut report) {
                Ok(()) => report.cleaned.push(target.label()),
                Err(e) => report.failed.push(format!("{}: {e}", target.label())),
            }
        }
        report
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_app_identity_under_known_roots() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("AtlasTest.exe");
        for bad in [
            "Windows",
            "Microsoft",
            "..",
            "AtlasTest.",
            "AtlasTest\\bad",
            "foo",
            "a:bcd",
            "WOW6432Node",
            "Programs",
        ] {
            assert!(!valid_name(bad));
        }
        assert!(candidates("Atlas", &exe).is_empty());
        let targets = candidates("AtlasTest", &exe);
        assert!(targets
            .iter()
            .any(|t| t.label() == r"HKCU\Software\AtlasTest"));
        assert!(targets.iter().all(|t| t.label().ends_with(r"\AtlasTest")));
        fs::write(&exe, "reinstalled").unwrap();
        assert!(candidates("AtlasTest", &exe).is_empty());
    }

    #[test]
    fn stale_tree_and_executables_are_never_recycled() {
        let dir = tempfile::tempdir().unwrap();
        let tree = Target::Directory(dir.path().to_owned());
        let before = tree.fingerprint().unwrap();
        fs::write(dir.path().join("data"), "changed").unwrap();
        assert!(tree.clean(&before, &mut Report::default()).is_err());
        assert!(dir.path().join("data").exists());
        fs::write(dir.path().join("another.exe"), "other").unwrap();
        assert!(tree.fingerprint().is_err());
    }

    #[test]
    fn registry_export_precedes_removal_and_failed_export_preserves_key() {
        let name = format!(r"Software\YeZiTest{}", random_id().unwrap());
        let (key, disposition) = root(false).create_subkey(&name).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        struct Fixture(String);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = root(false).delete_subkey_all(&self.0);
            }
        }
        let _fixture = Fixture(name.clone());
        key.create_subkey("Nested")
            .unwrap()
            .0
            .set_value("Test", &"IsolatedValue")
            .unwrap();
        drop(key);
        let target = Target::Registry {
            machine: false,
            key: name.clone(),
        };
        let snapshot = target.fingerprint().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let invalid = temp.path().join("not-a-directory");
        fs::write(&invalid, "test").unwrap();
        let mut report = Report::default();
        assert!(target
            .clean_with_backup(&snapshot, &mut report, &invalid)
            .is_err());
        assert!(root(false).open_subkey(&name).is_ok());
        target
            .clean_with_backup(&snapshot, &mut report, temp.path())
            .unwrap();
        assert!(root(false).open_subkey(&name).is_err());
        let file = fs::read(&report.backups[0]).unwrap();
        let utf16: Vec<_> = file
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert!(String::from_utf16_lossy(&utf16).contains("IsolatedValue"));
    }

    #[tokio::test]
    async fn preview_is_single_use_and_rechecks_entries() {
        let dir = tempfile::tempdir().unwrap();
        let tree = Target::Directory(dir.path().to_owned());
        let before = tree.fingerprint().unwrap();
        let state =
            crate::installer::TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        let plan = Plan {
            id: "org/test".into(),
            name: "Test".into(),
            exe: dir.path().join("app.exe"),
            created: Instant::now(),
            entries: vec![(tree, before)],
        };
        state
            .install_locks()
            .leftovers
            .pending
            .lock()
            .unwrap()
            .insert("ticket".into(), plan);
        fs::write(dir.path().join("new"), "data").unwrap();
        let report = clean(&state, "ticket".into(), vec![0, 0]).await.unwrap();
        assert_eq!(report.failed.len(), 1);
        assert!(report.cleaned.is_empty());
        assert!(clean(&state, "ticket".into(), vec![0]).await.is_err());
        assert!(dir.path().join("new").exists());
    }
}
