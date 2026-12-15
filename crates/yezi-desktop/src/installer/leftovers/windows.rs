use super::{History, InstallerHost, Outcome, Report};
#[path = "registry.rs"]
mod registry;
use crate::installer::managed;
use crate::installer::run_blocking;
use sha2::{Digest, Sha256};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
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
    generation: String,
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
    if exe.try_exists().unwrap_or(true) {
        return vec![];
    }
    locations(name, exe)
}
fn locations(name: &str, exe: &Path) -> Vec<Target> {
    if !valid_name(name)
        || !exe.is_absolute()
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

fn file_tree(
    path: &Path,
    hash: &mut Sha256,
    depth: usize,
    budget: &mut usize,
    remaining: &mut u64,
) -> io::Result<()> {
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
    for part in file_id(&open_node(path, 7)?)? {
        hash.update(part.to_le_bytes())
    }
    if meta.is_file() {
        *remaining = remaining
            .checked_sub(meta.len())
            .ok_or_else(|| io::Error::other("目录超出校验大小限制"))?;
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(path)?;
        if file.metadata()?.file_attributes() & 0x400 != 0
            || io::copy(&mut io::Read::take(file, meta.len() + 1), hash)? != meta.len()
        {
            return Err(io::Error::other("文件已改变"));
        }
    }
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(meta.creation_time().to_le_bytes());
    hash.update(meta.last_write_time().to_le_bytes());
    hash.update(meta.file_size().to_le_bytes());
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            file_tree(&entry?.path(), hash, depth + 1, budget, remaining)?;
        }
    }
    Ok(())
}

fn open_node(path: &Path, share: u32) -> io::Result<fs::File> {
    let f = fs::OpenOptions::new()
        .access_mode(0x80)
        .share_mode(share)
        .custom_flags(0x02000000 | 0x00200000)
        .open(path)?;
    if f.metadata()?.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("拒绝重解析点"));
    }
    Ok(f)
}
fn file_id(file: &fs::File) -> io::Result<[u32; 3]> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    // The file owns this live handle for the full call.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok([
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ])
    }
}
// Open from the volume root without sharing DELETE so parents cannot be replaced.
fn pin_path(path: &Path, create: bool) -> io::Result<Vec<fs::File>> {
    if !path.is_absolute()
        || path.to_string_lossy().starts_with(r"\\")
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(io::Error::other("需要本地绝对路径"));
    }
    let mut pins = vec![];
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if create && !p.try_exists()? {
            fs::create_dir(p)?
        }
        let f = open_node(p, 3)?;
        if !f.metadata()?.is_dir() {
            return Err(io::Error::other("无效目录"));
        }
        pins.push(f)
    }
    Ok(pins)
}

pub(in crate::installer) fn capture(name: &str) -> Vec<String> {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return vec![];
    };
    let exe = PathBuf::from(base)
        .join("Programs")
        .join(name)
        .join(format!("{name}.exe"));
    if !valid_name(name) {
        return vec![];
    }
    let mut missing = vec![];
    for t in locations(name, &exe).into_iter().chain(
        ["ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(|v| {
                std::env::var_os(v).map(|p| Target::Directory(PathBuf::from(p).join(name)))
            }),
    ) {
        let absent = match &t {
            Target::Directory(p) => {
                fs::symlink_metadata(p).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            }
            Target::Registry { machine, key } => root(*machine)
                .open_subkey_with_options_flags(key, REG_OPTION_OPEN_LINK, KEY_READ)
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
        };
        if absent {
            missing.push(t.label())
        }
    }
    missing
}

pub(in crate::installer) fn attest(
    before: &[String],
    app: &InstalledApp,
    previous: Option<&str>,
) -> String {
    let prior: Evidence = previous
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let exe = PathBuf::from(app.install_path.trim_matches('"'));
    let proof: Vec<_> = locations(&app.app_name, &exe)
        .into_iter()
        .filter_map(|t| Some((t.label(), t.binding(&exe)?)))
        .filter(|pair| before.contains(&pair.0) || prior.contains(pair))
        .collect();
    serde_json::to_string(&proof).unwrap_or_default()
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
                file_tree(path, &mut hash, 0, &mut 50000, &mut (256 * 1024 * 1024))?;
            }

            Self::Registry {
                machine: false,
                key,
            } if !key.contains("WOW6432Node\\") => return registry::fingerprint(key),
            Self::Registry { machine, key } => {
                root(*machine).open_subkey_with_options_flags(
                    key,
                    REG_OPTION_OPEN_LINK,
                    KEY_READ,
                )?;
            }
        }
        Ok(hash.finalize().into())
    }

    fn binding(&self, exe: &Path) -> Option<String> {
        match self {
            Self::Directory(path) if Some(path.as_path()) == exe.parent() => {
                let allowed = ["ProgramFiles", "ProgramFiles(x86)"]
                    .iter()
                    .filter_map(std::env::var_os)
                    .map(PathBuf::from)
                    .chain(
                        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs")),
                    )
                    .any(|base| Some(base.as_path()) == path.parent());
                if !allowed {
                    return None;
                }
                let f = open_node(path, 7).ok()?;
                Some(format!(
                    "{:?}-{}",
                    file_id(&f).ok()?,
                    f.metadata().ok()?.creation_time()
                ))
            }
            Self::Registry {
                machine: false,
                key,
            } if !key.contains("WOW6432Node\\") => {
                let k = root(false)
                    .open_subkey_with_options_flags(key, REG_OPTION_OPEN_LINK, KEY_READ)
                    .ok()?;
                ["ExecutablePath", "ApplicationPath", "Path"]
                    .into_iter()
                    .filter_map(|name| k.get_value::<String, _>(name).ok())
                    .find(|s| Path::new(s.trim_matches('"')) == exe)
            }
            _ => None,
        }
    }

    fn recycle_checked(&self, expected: &[u8; 32]) -> io::Result<()> {
        let Self::Directory(path) = self else {
            return Err(io::Error::other("无效目录"));
        };
        let _parents = pin_path(
            path.parent().ok_or_else(|| io::Error::other("无效目录"))?,
            false,
        )?;
        let dir = open_node(path, 7)?;
        if self.fingerprint()? != *expected || file_id(&dir)? != file_id(&open_node(path, 7)?)? {
            return Err(io::Error::other("目录已改变"));
        }
        recycle(path, &dir)
    }
}

fn recycle(path: &Path, dir: &fs::File) -> io::Result<()> {
    use ::windows::{
        core::HSTRING,
        Win32::{System::Com::*, UI::Shell::*},
    };
    fn perform(path: &Path, dir: &fs::File) -> ::windows::core::Result<bool> {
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
            if file_id(dir)
                .ok()
                .is_none_or(|id| open_node(path, 7).and_then(|f| file_id(&f)).ok() != Some(id))
            {
                return Ok(false);
            }
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(io::Error::other)?
    };
    let result = perform(path, dir);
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

type Evidence = Vec<(String, String)>;
fn collect(
    record: History,
    evidence: Evidence,
    prior: Option<Evidence>,
) -> (Plan, Vec<String>, Vec<String>) {
    let exe = PathBuf::from(record.target.trim_matches('"'));
    let mut entries = vec![];
    let mut errors = vec![];
    let mut read_only = vec![];
    for t in candidates(record.name.trim(), &exe) {
        let label = t.label();
        let proof = t
            .binding(&exe)
            .is_some_and(|id| evidence.contains(&(label.clone(), id)));
        if !proof {
            let exists = match &t {
                Target::Directory(p) => pin_path(p, false).map(|_| ()),
                Target::Registry { machine, key } => root(*machine)
                    .open_subkey_with_options_flags(key, REG_OPTION_OPEN_LINK, KEY_READ)
                    .map(|_| ()),
            };
            match exists {
                Ok(()) => read_only.push(label),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => errors.push(format!("{label}: {e}")),
            }
            continue;
        }
        match t.fingerprint() {
            Ok(hash)
                if prior
                    .as_ref()
                    .is_none_or(|v| v.contains(&(label.clone(), hex::encode(hash)))) =>
            {
                entries.push((t, hash))
            }
            Ok(_) => read_only.push(label),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => errors.push(format!("{label}: {e}")),
        }
    }
    (
        Plan {
            id: record.app_id,
            name: record.name,
            exe,
            created: Instant::now(),
            generation: String::new(),
            entries,
        },
        read_only,
        errors,
    )
}

fn record(app_id: String, name: String, target: String) -> History {
    History {
        id: format!("scan-{app_id}"),
        app_id,
        name,
        target,
        created: yezi_model::now_secs(),
        backup: None,
        digest: None,
        status: "scan".into(),
    }
}
fn persist(state: &dyn InstallerHost, r: &History) -> io::Result<()> {
    state
        .db()
        .map_err(io::Error::other)?
        .save_uninstall_history(
            &r.id,
            if r.backup.is_some() { "backup" } else { "scan" },
            &serde_json::to_string(r)?,
        )
        .map_err(io::Error::other)
}
fn load(state: &dyn InstallerHost, id: &str, kind: &str) -> crate::AppResult<History> {
    let json = state
        .db()?
        .uninstall_detail(id, kind)?
        .ok_or("记录不存在")?;
    serde_json::from_str(&json).map_err(|e| e.to_string().into())
}
fn base(state: &dyn InstallerHost) -> crate::AppResult<PathBuf> {
    Ok(state
        .installer_data_dir()
        .ok_or("缺少数据目录")?
        .join("backups")
        .join("registry"))
}
fn guard(
    state: &dyn InstallerHost,
    id: &str,
    name: &str,
) -> crate::AppResult<crate::installer::engine::InstallLockGuard> {
    let lock = state.install_locks().try_acquire(id)?;
    if state
        .db()?
        .get_managed_records()?
        .iter()
        .any(|a| a.app_id == id || a.app_name.trim().eq_ignore_ascii_case(name.trim()))
    {
        return Err("同名应用仍在管理列表中".into());
    }
    Ok(lock)
}

pub(in crate::installer) async fn scan(state: &dyn InstallerHost, app: InstalledApp) -> Outcome {
    let proof = state
        .db()
        .ok()
        .and_then(|db| managed::receipt(&db, &app).ok().flatten())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let r = record(app.app_id, app.app_name, app.install_path);
    preview(state, r, proof, None)
        .await
        .unwrap_or_else(|e| Outcome::Done {
            token: String::new(),
            items: vec![],
            read_only: vec![],
            warning: Some(e.to_string()),
        })
}

async fn preview(
    state: &dyn InstallerHost,
    mut r: History,
    proof: Evidence,
    prior: Option<Evidence>,
) -> crate::AppResult<Outcome> {
    let copy = r.clone();
    let evidence = proof.clone();
    let initial = prior.is_none();
    let (mut plan, read_only, errors) =
        run_blocking(move || collect(copy, evidence, prior)).await?;
    let items: Vec<_> = plan.entries.iter().map(|(t, _)| t.label()).collect();
    if initial {
        let allowed: Evidence = plan
            .entries
            .iter()
            .map(|(t, h)| (t.label(), hex::encode(h)))
            .collect();
        let nonce = random_id().map_err(|e| e.to_string())?;
        r.digest =
            Some(serde_json::to_string(&(proof, allowed, nonce)).map_err(|e| e.to_string())?);
        persist(state, &r).map_err(|e| e.to_string())?;
    }
    plan.generation = r.digest.clone().unwrap_or_default();
    let token = random_id().map_err(|e| e.to_string())?;
    let mut pending = state
        .install_locks()
        .leftovers
        .pending
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    pending.retain(|_, p| p.created.elapsed().as_secs() < 600 && p.id != plan.id);
    if !items.is_empty() {
        pending.insert(token.clone(), plan);
    }
    Ok(Outcome::Done {
        token,
        items,
        read_only,
        warning: (!errors.is_empty()).then(|| errors.join("\n")),
    })
}

pub(super) async fn rescan(state: &dyn InstallerHost, id: String) -> crate::AppResult<Outcome> {
    let r = load(state, &id, "scan")?;
    let _guard = guard(state, &r.app_id, &r.name)?;
    if Path::new(r.target.trim_matches('"'))
        .try_exists()
        .unwrap_or(true)
    {
        return Err("主程序仍存在或无法核实".into());
    }
    let (proof, allowed, _nonce): (Evidence, Evidence, String) =
        serde_json::from_str(r.digest.as_deref().ok_or("无扫描凭据")?)
            .map_err(|e| e.to_string())?;
    preview(state, r, proof, Some(allowed)).await
}

pub(super) async fn restore(state: &dyn InstallerHost, id: String) -> crate::AppResult<()> {
    let mut r = load(state, &id, "backup")?;
    let _guard = guard(state, &r.app_id, &r.name)?;
    if r.status == "restored" {
        return Err("已恢复".into());
    }
    let dir = base(state)?;
    let scan_id = format!("scan-{}", r.app_id);
    if let Some(json) = state.db()?.uninstall_detail(&scan_id, "scan")? {
        let scan: History = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        if Path::new(scan.target.trim_matches('"'))
            .try_exists()
            .unwrap_or(true)
        {
            return Err("主程序已恢复或无法核实".into());
        }
    }
    let copy = r.clone();
    run_blocking(move || registry::restore(&dir, &copy))
        .await?
        .map_err(|e| e.to_string())?;
    // A rescan must never offer a just-restored key for deletion again.
    if let Ok(mut scan) = load(state, &scan_id, "scan") {
        if let Ok((proof, mut allowed, nonce)) = serde_json::from_str::<(Evidence, Evidence, String)>(
            scan.digest.as_deref().unwrap_or_default(),
        ) {
            allowed.retain(|(label, _)| !label.eq_ignore_ascii_case(&r.target));
            scan.digest =
                Some(serde_json::to_string(&(proof, allowed, nonce)).map_err(|e| e.to_string())?);
            persist(state, &scan).map_err(|e| e.to_string())?;
        }
    }
    r.status = "restored".into();
    persist(state, &r).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) async fn clean(
    state: &dyn InstallerHost,
    token: String,
    mut selected: Vec<usize>,
) -> crate::AppResult<Report> {
    let pending = &state.install_locks().leftovers.pending;
    let lock = || pending.lock().unwrap_or_else(|p| p.into_inner());
    selected.sort_unstable();
    selected.dedup();
    let (id, name) = {
        let plans = lock();
        let plan = plans.get(&token).ok_or("清理请求已失效")?;
        if plan.created.elapsed().as_secs() >= 600
            || selected.is_empty()
            || selected.iter().any(|&i| i >= plan.entries.len())
        {
            return Err("清理请求已过期或选择无效".into());
        }
        (plan.id.clone(), plan.name.clone())
    };
    let _guard = guard(state, &id, &name)?;
    let current = load(state, &format!("scan-{id}"), "scan")?;
    if !lock()
        .get(&token)
        .is_some_and(|p| current.digest.as_ref() == Some(&p.generation))
    {
        return Err("安装状态已改变，请重新扫描".into());
    }
    let plan = lock().remove(&token).ok_or("清理请求已失效")?;
    let mut report = Report::default();
    for i in selected {
        let (target, hash) = &plan.entries[i];
        let label = target.label();
        let result =
            if plan.exe.try_exists().unwrap_or(true) || plan.created.elapsed().as_secs() >= 600 {
                Err(io::Error::other("主程序已存在或请求过期"))
            } else {
                match target {
                    Target::Directory(path) => {
                        let t = Target::Directory(path.clone());
                        let expected = *hash;
                        run_blocking(move || t.recycle_checked(&expected)).await?
                    }
                    Target::Registry {
                        machine: false,
                        key,
                    } if !key.contains("WOW6432Node\\") => {
                        let dir = base(state)?;
                        let r = record(id.clone(), name.clone(), label.clone());
                        let db = state.history_db().ok_or("备份记录不可用")?;
                        let key = key.clone();
                        let hash = *hash;
                        let (result, backup) = run_blocking(move || {
                            let mut file = None;
                            let result = registry::clean(&dir, r, &key, &hash, |backup| {
                                db.lock()
                                    .map_err(|_| io::Error::other("数据库不可用"))?
                                    .save_uninstall_history(
                                        &backup.id,
                                        "backup",
                                        &serde_json::to_string(backup)?,
                                    )
                                    .map_err(io::Error::other)?;
                                file = backup.backup.clone();
                                Ok(())
                            });
                            (result, file)
                        })
                        .await?;
                        report.backups.extend(backup);
                        result
                    }
                    _ => Err(io::Error::other("仅供查看")),
                }
            };
        match result {
            Ok(()) => report.cleaned.push(label),
            Err(e) => report.failed.push(format!("{label}: {e}")),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn same_name_is_read_only_and_restoration_invalidates_old_scans() {
        let tmp = tempfile::tempdir().unwrap();
        let mut state =
            crate::installer::TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        state.data_dir = Some(tmp.path().to_path_buf());
        let name = format!("YeZiFixture{}", random_id().unwrap());
        let exe = tmp.path().join(format!("{name}.exe"));
        let key_name = format!(r"Software\{name}");
        let before = capture(&name);
        let (key, created) = root(false).create_subkey(&key_name).unwrap();
        assert_eq!(created, REG_CREATED_NEW_KEY);
        struct Fixture(String);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = root(false).delete_subkey_all(&self.0);
            }
        }
        let _cleanup = Fixture(key_name.clone());
        key.set_value("ExecutablePath", &exe.to_str().unwrap())
            .unwrap();
        drop(key);
        let app: InstalledApp = serde_json::from_value(serde_json::json!({
            "app_id":"test/unique","app_name":name,"install_path":exe,
            "version":"1","installed_at":100,"install_method":"setup_exe",
            "asset_name":"","asset_sha256":""
        }))
        .unwrap();
        let Outcome::Done {
            items, read_only, ..
        } = scan(&state, app.clone()).await
        else {
            panic!()
        };
        assert!(items.is_empty());
        assert_eq!(read_only, vec![format!(r"HKCU\{key_name}")]);
        managed::save_receipt(&state.db().unwrap(), &app, &attest(&before, &app, None)).unwrap();
        let Outcome::Done { items, token, .. } = scan(&state, app.clone()).await else {
            panic!()
        };
        assert_eq!(items, read_only);
        let report = clean(&state, token, vec![0]).await.unwrap();
        assert!(report.failed.is_empty(), "{report:?}");
        assert_eq!(report.cleaned, items);
        let backup = super::super::history(&state)
            .unwrap()
            .into_iter()
            .find(|r| r.status == "removed")
            .unwrap();
        assert!(Path::new(backup.backup.as_ref().unwrap()).starts_with(tmp.path()));
        restore(&state, backup.id).await.unwrap();
        let Outcome::Done {
            items, read_only, ..
        } = rescan(&state, "scan-test/unique".into()).await.unwrap()
        else {
            panic!()
        };
        assert!(items.is_empty());
        assert_eq!(read_only.len(), 1);
        managed::record_installed(&state.db().unwrap(), &app).unwrap();
        assert!(rescan(&state, "scan-test/unique".into()).await.is_err());
    }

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
        assert!(tree.recycle_checked(&before).is_err());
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
        key.set_value("Number", &42u32).unwrap();
        key.set_value("Long", &1234567890123456u64).unwrap();
        key.set_value("", &"应用测试").unwrap();
        drop(key);
        let target = Target::Registry {
            machine: false,
            key: name.clone(),
        };
        let snapshot = target.fingerprint().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let invalid = temp.path().join("not-a-directory");
        fs::write(&invalid, "test").unwrap();
        let r = record("test/app".into(), "App".into(), String::new());
        assert!(registry::clean(&invalid, r.clone(), &name, &snapshot, |_| Ok(())).is_err());
        assert!(root(false).open_subkey(&name).is_ok());
        let saved = std::cell::RefCell::new(r.clone());
        registry::clean(temp.path(), r, &name, &snapshot, |v| {
            saved.replace(v.clone());
            Ok(())
        })
        .unwrap();
        assert!(root(false).open_subkey(&name).is_err());
        let saved = saved.into_inner();
        // The generated file contains only this test's random HKCU key.
        let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/reg.exe");
        let status = std::process::Command::new(tool)
            .arg("import")
            .arg(saved.backup.as_ref().unwrap())
            .output()
            .unwrap();
        assert!(status.status.success());
        assert_eq!(target.fingerprint().unwrap(), snapshot);
        root(false).delete_subkey_all(&name).unwrap();
        registry::restore(temp.path(), &saved).unwrap();
        assert_eq!(target.fingerprint().unwrap(), snapshot);
        assert!(registry::restore(temp.path(), &saved).is_err());
        fs::write(saved.backup.as_ref().unwrap(), "changed").unwrap();
        assert!(registry::restore(temp.path(), &saved).is_err());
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
            generation: String::new(),
            entries: vec![(tree, before)],
        };
        state
            .install_locks()
            .leftovers
            .pending
            .lock()
            .unwrap()
            .insert("ticket".into(), plan);
        let mut rec = record("org/test".into(), "Test".into(), String::new());
        rec.digest = Some(String::new());
        persist(&state, &rec).unwrap();
        let busy = state.install_locks.try_acquire("org/test").unwrap();
        assert!(clean(&state, "ticket".into(), vec![0]).await.is_err());
        drop(busy);
        fs::write(dir.path().join("new"), "data").unwrap();
        let report = clean(&state, "ticket".into(), vec![0, 0]).await.unwrap();
        assert_eq!(report.failed.len(), 1);
        assert!(report.cleaned.is_empty());
        assert!(clean(&state, "ticket".into(), vec![0]).await.is_err());
        assert!(dir.path().join("new").exists());
    }
}
