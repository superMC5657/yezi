#[path = "files.rs"]
mod files;
use super::policy;
use super::{Candidate, CandidateKind, EvidenceState, History, InstallerHost, Outcome, Report};
use crate::{
    installer::{
        coordination::{current_guard, InstallLockGuard},
        run_blocking,
    },
    AppResult,
};
pub(in crate::installer) use files::{
    file_proof, pin_path, pin_program, private, quarantine_file, verify_downloaded,
};
#[path = "registry.rs"]
mod registry;
use policy::journal::{
    backup_stamp, load, random_id, register, scan_info, transition, Evidence, Scan, STALE,
};
use rusqlite::params;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};
use winreg::{enums::*, RegKey};
use yezi_db::Database;
use yezi_model::models::InstalledApp;

pub(super) fn is_local_path(path: &str) -> bool {
    if matches!(path.as_bytes(), [drive,b':',b'\\'] if drive.is_ascii_alphabetic()) {
        let root: Vec<_> = path.encode_utf16().chain([0]).collect();
        // SAFETY: root is a zero-terminated drive name.
        return unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) }
            == 3;
    }
    files::validate(Path::new(path.trim_end_matches('\\'))).is_ok()
}

/// Pin and verify all ancestors. Only the user, administrators and SYSTEM may
/// have access to an automatically published, application-owned directory.
pub(in crate::installer) fn pin_private_command_dir(path: &Path) -> io::Result<Vec<fs::File>> {
    let pins = files::pin_path(path, false)?;
    files::private(
        pins.last()
            .ok_or_else(|| io::Error::other("缺少命令目录"))?,
    )?;
    Ok(pins)
}
const TTL: u64 = 600;
#[derive(Clone)]
pub(in crate::installer) struct Plan {
    record: History,
    scan: Scan,
    created: Instant,
    entries: Vec<(Target, [u8; 32], u64)>,
}

#[derive(Debug, Clone)]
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
    for (base, install) in roots() {
        let dir = base.join(name);
        if !install || exe.parent() == Some(dir.as_path()) {
            targets.push(Target::Directory(dir));
        }
    }
    for machine in [false, true] {
        targets.push(Target::Registry {
            machine,
            key: format!(r"Software\{name}"),
        });
    }
    targets
}

fn roots() -> Vec<(PathBuf, bool)> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{Globalization::lstrlenW, System::Com::CoTaskMemFree, UI::Shell::*};
    let mut paths = vec![];
    for (index, (id, install)) in [
        (FOLDERID_LocalAppData, false),
        (FOLDERID_RoamingAppData, false),
        (FOLDERID_ProgramData, false),
        (FOLDERID_ProgramFiles, true),
        (FOLDERID_ProgramFilesX86, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut out = std::ptr::null_mut();
        // SAFETY: known folder API returns a task-allocated UTF-16 string.
        unsafe {
            let status = SHGetKnownFolderPath(&id, 0, std::ptr::null_mut(), &mut out);
            if !out.is_null() {
                if status == 0 {
                    let s = std::slice::from_raw_parts(out, lstrlenW(out) as usize);
                    let path = PathBuf::from(OsString::from_wide(s));
                    if files::validate(&path).is_ok() && !paths.contains(&(path.clone(), install)) {
                        if index == 0 {
                            paths.push((path.join("Programs"), true));
                        }
                        paths.push((path, install));
                    }
                }
                CoTaskMemFree(out.cast());
            }
        }
    }
    paths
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

    fn installed(&self, exe: &Path) -> bool {
        match self {
            Self::Directory(p) => {
                Some(p.as_path()) == exe.parent()
                    && roots()
                        .into_iter()
                        .any(|(base, install)| install && p.parent() == Some(base.as_path()))
            }
            Self::Registry { machine, key } => {
                !*machine && key.strip_prefix(r"Software\").is_some_and(valid_name)
            }
        }
    }
    fn snapshot(&self, exe: &Path, install: bool) -> io::Result<([u8; 32], u64)> {
        match self {
            Self::Directory(path) => files::directory(path, install.then_some(exe)),
            Self::Registry {
                machine: false,
                key,
            } => registry::product(key, exe),
            _ => Err(io::Error::other("机器级注册表只读")),
        }
    }
    fn exists(&self) -> io::Result<()> {
        match self {
            Self::Directory(path) => files::pin_path(path, false).map(drop),
            Self::Registry { machine, key } => root(*machine)
                .open_subkey_with_options_flags(
                    key,
                    REG_OPTION_OPEN_LINK,
                    KEY_READ | KEY_WOW64_64KEY,
                )
                .map(drop),
        }
    }
}

pub(in crate::installer) fn capture(name: &str) -> Vec<String> {
    if !valid_name(name) {
        return vec![];
    }
    roots()
        .into_iter()
        .filter(|(_, install)| *install)
        .map(|(base, _)| Target::Directory(base.join(name)))
        .chain([Target::Registry {
            machine: false,
            key: format!(r"Software\{name}"),
        }])
        .filter(|t| {
            t.exists()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        })
        .map(|t| t.label())
        .collect()
}

pub(in crate::installer) fn attest(
    before: &[String],
    app: &InstalledApp,
    previous: Option<&str>,
) -> String {
    let prior: Evidence = previous
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let exe = Path::new(app.install_path.trim_matches('"'));
    if files::file_proof(exe).is_err() {
        return "[]".into();
    }
    let proof: Evidence = locations(&app.app_name, exe)
        .into_iter()
        .filter(|t| t.installed(exe))
        .filter_map(|t| Some((t.label(), hex::encode(t.snapshot(exe, true).ok()?.0))))
        .filter(|pair| before.contains(&pair.0) || prior.contains(pair))
        .collect();
    serde_json::to_string(&proof).unwrap_or_default()
}

fn start_scan(
    state: &dyn InstallerHost,
    guard: &InstallLockGuard,
    mut op: History,
    evidence: Evidence,
) -> AppResult<History> {
    let db = state.db()?;
    if op.status!="removed" || op.installation_id.is_none() || op.digest.is_some() ||
        !db.record_exists("SELECT 1 FROM lifecycle_operations WHERE id=?1 AND app_id=?2 AND installation_id=?3 AND kind='uninstall' AND status='removed'",params![op.id,op.app_id,op.installation_id])?{
        return Err(STALE.into());
    }
    let mut row = op.clone();
    row.id = format!("scan-{}", random_id()?);
    row.status = "scan".into();
    row.digest = Some(serde_json::to_string(&Scan {
        operation: op.id.clone(),
        epoch: random_id()?,
        revision: db.installation_revision(&op.app_id)?,
        stamp: guard.app_revision(&op.app_id)?,
        evidence,
        recovery_only: vec![],
    })?);
    let old = serde_json::to_string(&op)?;
    op.digest = Some(row.id.clone());
    let linked = serde_json::to_string(&op)?;
    let json = serde_json::to_string(&row)?;
    db.durable(|| {
        if db.exec_write(
            "UPDATE uninstall_history SET detail=?3 WHERE id=?1 AND kind='operation' AND detail=?2",
            params![op.id, old, linked],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        db.exec_write(
            "INSERT INTO uninstall_history VALUES(?1,'scan',?2,unixepoch())",
            params![row.id, json],
        )?;
        Ok(())
    })?;
    Ok(row)
}

fn unchanged(db: &Database, r: &History, scan: &Scan) -> AppResult<()> {
    let op = load(db, &scan.operation, "operation")?;
    if op.digest.as_ref() != Some(&r.id)
        || op.app_id != r.app_id
        || op.installation_id != r.installation_id
        || op.version != r.version
        || op.target != r.target
        || op.name != r.name
        || op.status != "removed"
        || db.installation_revision(&r.app_id)? != scan.revision
    {
        return Err(STALE.into());
    }
    let exe = Path::new(r.target.trim_matches('"'));
    let dir = exe.parent().ok_or(STALE)?;
    let normalized = |p: &Path| p.to_string_lossy().replace('/', r"\").to_lowercase();
    if db.get_managed_records()?.iter().any(|a| {
        let path = Path::new(a.install_path.trim_matches('"'));
        a.app_id == r.app_id
            || a.app_name.trim().eq_ignore_ascii_case(r.name.trim())
            || Path::new(&normalized(path)).starts_with(normalized(dir))
            || (!path.as_os_str().is_empty()
                && Path::new(&normalized(dir)).starts_with(normalized(path)))
    }) {
        return Err("安装位置已被其他应用使用或已重新纳管".into());
    }
    Ok(())
}

fn absent(exe: &Path) -> io::Result<()> {
    files::validate(exe)?;
    match fs::symlink_metadata(exe) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(io::Error::other("原目标仍存在或不可验证")),
    }
}

fn collect(mut plan: Plan) -> (Plan, Vec<Candidate>) {
    let mut allowed = vec![];
    let mut blocked = vec![];
    let exe = Path::new(plan.record.target.trim_matches('"'));
    for t in locations(&plan.record.name, exe) {
        let label = t.label();
        let kind = match &t {
            Target::Directory(_) => CandidateKind::Directory,
            Target::Registry { .. } => CandidateKind::Registry,
        };
        let proof = plan.scan.evidence.iter().find(|(p, _)| p == &label);
        let mut candidate = Candidate {
            id: 0,
            kind,
            target: label,
            evidence: EvidenceState::Possible,
            reason: "无安装时的独占凭据，仅供查看".into(),
            size_bytes: None,
            can_clean: false,
            can_open: false,
        };
        match t.exists() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                candidate.evidence = EvidenceState::Blocked;
                candidate.reason = e.to_string();
            }
            Ok(()) if !t.installed(exe) => {
                candidate.evidence = EvidenceState::Blocked;
                candidate.reason = "共享数据或机器级位置不允许清理".into();
            }
            Ok(()) => {
                if let Some((_, digest)) = proof {
                    match t.snapshot(exe, false) {
                        Ok((hash, size)) if &hex::encode(hash) == digest => {
                            candidate.id = allowed.len();
                            candidate.evidence = EvidenceState::Verified;
                            candidate.reason = "已核实安装时的独占凭据，清理后保留恢复副本".into();
                            candidate.can_clean = true;
                            candidate.can_open = matches!(&t, Target::Directory(_));
                            candidate.size_bytes = Some(size);
                            plan.entries.push((t, hash, size));
                            allowed.push(candidate);
                            continue;
                        }
                        Ok(_) => {
                            candidate.evidence = EvidenceState::Conflict;
                            candidate.reason = "安装后对象或内容已变化".into();
                        }
                        Err(e) => {
                            candidate.evidence = EvidenceState::Blocked;
                            candidate.reason = e.to_string();
                        }
                    }
                }
            }
        }
        blocked.push(candidate);
    }
    for mut c in blocked {
        c.id = allowed.len();
        allowed.push(c);
    }
    (plan, allowed)
}

async fn preview(
    state: &dyn InstallerHost,
    guard: &InstallLockGuard,
    mut record: History,
) -> AppResult<Outcome> {
    let mut scan = scan_info(&record)?;
    let old = serde_json::to_string(&record)?;
    scan.epoch = random_id()?;
    scan.clear_stale(&guard.app_revision(&record.app_id)?);
    record.digest = Some(serde_json::to_string(&scan)?);
    let new = serde_json::to_string(&record)?;
    {
        let db = state.db()?;
        // Revoke first, even if the new scan fails or the client disconnects.
        db.durable(|| policy::advance(&db, &record.id, &old, &new))?;
        unchanged(&db, &record, &scan)?;
    }
    absent(Path::new(record.target.trim_matches('"')))?;
    let plan = Plan {
        record,
        scan,
        created: Instant::now(),
        entries: vec![],
    };
    let (plan, candidates) = run_blocking(move || collect(plan)).await?;
    let items: Vec<_> = candidates
        .iter()
        .filter(|c| c.can_clean)
        .map(|c| c.target.clone())
        .collect();
    let read_only = candidates
        .iter()
        .filter(|c| !c.can_clean)
        .map(|c| c.target.clone())
        .collect();
    let mut token = String::new();
    let mut all = state
        .install_locks()
        .leftovers
        .pending
        .lock()
        .map_err(|_| STALE)?;
    all.retain(|_, p| p.created.elapsed().as_secs() < TTL && p.record.app_id != plan.record.app_id);
    if !items.is_empty() {
        if all.len() >= 128 {
            return Err("确认请求过多".into());
        }
        token = random_id()?;
        all.insert(token.clone(), plan);
    }
    Ok(Outcome::Done {
        token,
        items,
        read_only,
        candidates,
        warning: None,
    })
}

pub(in crate::installer) async fn scan(
    state: &dyn InstallerHost,
    app: InstalledApp,
    record: History,
    receipt: Option<String>,
) -> Outcome {
    let result: AppResult<Outcome> = async {
        let guard = current_guard().ok_or(STALE)?;
        if app.app_id != record.app_id || app.install_path != record.target {
            return Err(STALE.into());
        }
        let proof = receipt
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let row = start_scan(state, &guard, record, proof)?;
        preview(state, &guard, row).await
    }
    .await;
    result.unwrap_or_else(|e| Outcome::Done {
        token: String::new(),
        items: vec![],
        read_only: vec![],
        candidates: vec![],
        warning: Some(format!("卸载已完成，扫描未完成：{e}")),
    })
}

pub(super) async fn rescan(state: &dyn InstallerHost, id: String) -> AppResult<Outcome> {
    let row = {
        let db = state.db()?;
        if db.uninstall_detail(&id, "operation")?.is_some() {
            load(&db, &id, "operation")?
        } else {
            load(&db, &id, "scan")?
        }
    };
    let guard = state.install_locks().try_acquire(&row.app_id)?;
    let row = if row.status == "removed" {
        if let Some(id) = &row.digest {
            let db = state.db()?;
            load(&db, id, "scan")?
        } else {
            let stamp = guard.app_revision(&row.app_id)?;
            let proof = super::super::review::removed_evidence(state, &row, &stamp)?;
            start_scan(state, &guard, row, proof)?
        }
    } else {
        row
    };
    guard.scope(preview(state, &guard, row)).await
}

fn base(state: &dyn InstallerHost) -> AppResult<PathBuf> {
    Ok(state
        .installer_data_dir()
        .ok_or("缺少数据目录")?
        .join("backups"))
}

fn clean_entry(
    state: &dyn InstallerHost,
    plan: &Plan,
    index: usize,
    base: PathBuf,
) -> AppResult<impl FnOnce() -> (AppResult<()>, Option<String>, bool) + Send + 'static> {
    let (target, hash, size) = plan.entries[index].clone();
    let db = state.history_db().ok_or("备份记录不可用")?;
    let scan_id = plan.record.id.clone();
    let mut row = plan.record.clone();
    let exe = PathBuf::from(row.target.trim_matches('"'));
    row.id = random_id()?;
    row.target = target.label();
    row.created = yezi_model::now_secs();
    row.size_bytes = Some(size);
    row.digest = None;
    let created = plan.created;
    Ok(move || {
        let mut backup = None;
        let mut done = false;
        let save = |r: &History| -> AppResult<()> {
            let store = db.lock().map_err(|_| STALE)?;
            register(&store, &scan_id, r)
        };
        let result = (|| -> AppResult<()> {
            if created.elapsed().as_secs() >= TTL || !target.installed(&exe) {
                return Err(STALE.into());
            }
            absent(&exe)?;
            let status = match target {
                Target::Directory(path) => {
                    let dest = base.join("quarantine").join(&row.id);
                    let _pins = files::private_dir(dest.parent().ok_or(STALE)?, true)?;
                    row.backup = Some(dest.to_str().ok_or(STALE)?.to_owned());
                    row.digest = Some(hex::encode(hash));
                    row.status = "quarantine_pending".into();
                    save(&row)?;
                    backup = row.backup.clone();
                    files::quarantine_dir(&path, &dest, &hash)?;
                    "quarantined"
                }
                Target::Registry {
                    machine: false,
                    key,
                } => {
                    registry::clean(
                        &base.join("registry"),
                        &mut row,
                        &key,
                        &exe,
                        &hash,
                        &scan_id,
                        |r| {
                            save(r).map_err(io::Error::other)?;
                            backup = r.backup.clone();
                            Ok(())
                        },
                    )?;
                    "removed"
                }
                _ => return Err(STALE.into()),
            };
            done = true;
            let store = db.lock().map_err(|_| "已清理，记录待核对")?;
            transition(&store, &row, status, None)
                .map_err(|e| format!("已清理，记录待核对：{e}"))?;
            Ok(())
        })();
        (result, backup, done)
    })
}

fn verified_plan(
    state: &dyn InstallerHost,
    guard: &InstallLockGuard,
    plan: &Plan,
) -> AppResult<String> {
    if plan.created.elapsed().as_secs() >= TTL
        || guard.app_revision(&plan.record.app_id)? != plan.scan.stamp
    {
        return Err(STALE.into());
    }
    let detail = serde_json::to_string(&plan.record)?;
    let db = state.db()?;
    unchanged(&db, &plan.record, &plan.scan)?;
    if db.uninstall_detail(&plan.record.id, "scan")?.as_ref() != Some(&detail) {
        return Err(STALE.into());
    }
    Ok(detail)
}

/// Path selection is derived only from the active, verified plan. This
/// read-only action leaves the cleanup permit available for later review.
pub(super) fn open_directory(
    state: &dyn InstallerHost,
    token: &str,
    id: usize,
    open: fn(&Path) -> AppResult<bool>,
) -> AppResult<bool> {
    let pending = &state.install_locks().leftovers.pending;
    let plan = pending
        .lock()
        .map_err(|_| STALE)?
        .get(token)
        .cloned()
        .ok_or(STALE)?;
    let Some((Target::Directory(path), expected, size)) = plan.entries.get(id) else {
        return Err("该候选没有已核实的可打开目录".into());
    };
    let exe = Path::new(plan.record.target.trim_matches('"'));
    // A verified Directory always corresponds to the exact parent of the
    // original program. Never open a caller-supplied path or a display label.
    if Some(path.as_path()) != exe.parent()
        || !plan
            .scan
            .evidence
            .contains(&(path.to_string_lossy().into_owned(), hex::encode(expected)))
    {
        return Err(STALE.into());
    }
    let guard = state.install_locks().try_acquire(&plan.record.app_id)?;
    guard.lock_path(path)?;
    guard.lock_path(exe)?;
    verified_plan(state, &guard, &plan)?;
    absent(exe)?;
    let _pins = files::pin_path(path, false)?;
    if files::directory(path, None)? != (*expected, *size) {
        return Err(STALE.into());
    }
    verified_plan(state, &guard, &plan)?;
    absent(exe)?;
    // Linearize authorization immediately before the callback. A revoked or
    // replaced in-memory preview must not survive the blocking recheck.
    if !pending
        .lock()
        .map_err(|_| STALE)?
        .get(token)
        .is_some_and(|current| {
            current.record.id == plan.record.id
                && current.scan.epoch == plan.scan.epoch
                && current.created == plan.created
        })
    {
        return Err(STALE.into());
    }
    open(path)
}

pub(super) async fn clean(
    state: &dyn InstallerHost,
    token: String,
    mut selected: Vec<usize>,
) -> AppResult<Report> {
    let pending = &state.install_locks().leftovers.pending;
    selected.sort_unstable();
    selected.dedup();
    let p = pending
        .lock()
        .map_err(|_| STALE)?
        .get(&token)
        .cloned()
        .ok_or(STALE)?;
    if p.created.elapsed().as_secs() >= TTL
        || selected.is_empty()
        || selected.iter().any(|&i| i >= p.entries.len())
    {
        return Err(STALE.into());
    }
    let guard = state.install_locks().try_acquire(&p.record.app_id)?;
    for &i in &selected {
        match &p.entries[i].0 {
            Target::Directory(path) => guard.lock_path(path)?,
            t => guard.lock_registry(&t.label())?,
        }
    }
    guard.lock_path(Path::new(p.record.target.trim_matches('"')))?;
    let base = base(state)?;
    let mut plan = pending
        .lock()
        .map_err(|_| STALE)?
        .remove(&token)
        .ok_or(STALE)?;
    let old = verified_plan(state, &guard, &plan)?;
    guard.invalidate()?;
    plan.scan.stamp = guard.app_revision(&plan.record.app_id)?;
    plan.scan.epoch = random_id()?;
    plan.record.digest = Some(serde_json::to_string(&plan.scan)?);
    let new = serde_json::to_string(&plan.record)?;
    {
        let db = state.db()?;
        db.durable(|| policy::advance(&db, &plan.record.id, &old, &new))?;
    }
    let mut report = Report::default();
    for i in selected {
        let label = plan.entries[i].0.label();
        let result: AppResult<()> = async {
            {
                let db = state.db()?;
                unchanged(&db, &plan.record, &plan.scan)?;
            }
            let job = clean_entry(state, &plan, i, base.clone())?;
            let (result, backup, done) = guard.scope(run_blocking(job)).await?;
            report.backups.extend(backup);
            if done {
                report.cleaned.push(label.clone());
            }
            result
        }
        .await;
        if let Err(e) = result {
            report.failed.push(format!("{label}: {e}"));
        }
    }
    Ok(report)
}

fn backup_scan(state: &dyn InstallerHost, r: &History) -> AppResult<History> {
    if r.id.len() != 32
        || !r.id.bytes().all(|b| b.is_ascii_hexdigit())
        || r.backup.is_none()
        || r.digest.is_none()
    {
        return Err("旧版备份缺少身份绑定".into());
    }
    let db = state.db()?;
    let scan_id:String=db.query_scalar_opt(
        "SELECT scan_id FROM backup_bindings WHERE backup_id=?1 AND installation_id=?2 AND size_bytes=?3 AND status=?4",
        params![r.id,r.installation_id,r.size_bytes,r.status]
    )?.ok_or(STALE)?;
    let row = load(&db, &scan_id, "scan")?;
    let scan = scan_info(&row)?;
    if row.app_id != r.app_id
        || row.installation_id != r.installation_id
        || row.name != r.name
        || row.version != r.version
    {
        return Err(STALE.into());
    }
    unchanged(&db, &row, &scan)?;
    Ok(row)
}

struct Quarantine {
    from: PathBuf,
    to: PathBuf,
    expected: [u8; 32],
}

fn directory_paths(state: &dyn InstallerHost, r: &History, row: &History) -> AppResult<Quarantine> {
    let from = base(state)?.join("quarantine").join(&r.id);
    let to = PathBuf::from(&r.target);
    let exe = Path::new(row.target.trim_matches('"'));
    if from.to_str() != r.backup.as_deref() || !Target::Directory(to.clone()).installed(exe) {
        return Err(STALE.into());
    }
    let digest = r.digest.as_deref().ok_or(STALE)?;
    if !scan_info(row)?.recovery_matches(&r.target, digest) {
        return Err(STALE.into());
    }
    let expected: [u8; 32] = hex::decode(digest)
        .map_err(|_| STALE)?
        .try_into()
        .map_err(|_| STALE)?;
    Ok(Quarantine { from, to, expected })
}

fn lock_backup(
    state: &dyn InstallerHost,
    guard: &InstallLockGuard,
    r: &History,
    row: &History,
) -> AppResult<Option<Quarantine>> {
    let dir = if r.target.starts_with(r"HKCU\Software\") {
        if !matches!(r.status.as_str(), "removed" | "exported" | "restoring") {
            return Err(STALE.into());
        }
        guard.lock_registry(&r.target)?;
        None
    } else {
        if !matches!(
            r.status.as_str(),
            "quarantined" | "quarantine_pending" | "restoring"
        ) {
            return Err(STALE.into());
        }
        let dir = directory_paths(state, r, row)?;
        guard.lock_path(&dir.from)?;
        guard.lock_path(&dir.to)?;
        Some(dir)
    };
    guard.lock_path(Path::new(row.target.trim_matches('"')))?;
    Ok(dir)
}

fn verified_permit(
    state: &dyn InstallerHost,
    guard: &InstallLockGuard,
    r: &History,
    row: &History,
    dir: Option<&Quarantine>,
) -> AppResult<String> {
    // Bind the exact verified rows, not a lookup by the current product name.
    let stamp = guard.app_revision(&r.app_id)?;
    let permission = {
        let db = state.db()?;
        backup_stamp(&db, r, row, &stamp)?
    };
    absent(Path::new(row.target.trim_matches('"')))?;
    if let Some(dir) = dir {
        absent(&dir.to)?;
        let _pins = files::private_dir(dir.from.parent().ok_or(STALE)?, false)?;
        if files::directory(&dir.from, None)?.0 != dir.expected {
            return Err("隔离副本已变化".into());
        }
    } else {
        registry::check(&base(state)?.join("registry"), r, row, false)?;
    }
    Ok(permission)
}

pub(super) fn permit(state: &dyn InstallerHost, r: &History, delete: bool) -> AppResult<String> {
    if delete {
        return Err("无法原子删除成对备份文件，已保留完整备份".into());
    }
    let guard = state.install_locks().try_acquire(&r.app_id)?;
    let row = backup_scan(state, r)?;
    let dir = lock_backup(state, &guard, r, &row)?;
    verified_permit(state, &guard, r, &row, dir.as_ref())
}

pub(super) async fn execute_backup(
    state: &dyn InstallerHost,
    id: String,
    delete: bool,
    expected: String,
) -> AppResult<()> {
    if delete {
        return Err("无法原子删除成对备份文件，已保留完整备份".into());
    }
    let r = {
        let db = state.db()?;
        load(&db, &id, "backup")?
    };
    let guard = state.install_locks().try_acquire(&r.app_id)?;
    let row = backup_scan(state, &r)?;
    let dir = lock_backup(state, &guard, &r, &row)?;
    if verified_permit(state, &guard, &r, &row, dir.as_ref())? != expected {
        return Err(STALE.into());
    }
    let base = base(state)?.join("registry");
    let db = state.history_db().ok_or("记录不可用")?;
    guard.invalidate()?;
    let updated_stamp = guard.app_revision(&r.app_id)?;
    let row = {
        let store = state.db()?;
        transition(&store, &r, "restoring", Some((&row, updated_stamp)))?;
        load(&store, &row.id, "scan")?
    };
    guard
        .scope(run_blocking(move || -> AppResult<()> {
            absent(Path::new(row.target.trim_matches('"')))?;
            if let Some(dir) = dir {
                let _pins = files::private_dir(dir.from.parent().ok_or(STALE)?, false)?;
                files::quarantine_dir(&dir.from, &dir.to, &dir.expected)?;
            } else {
                registry::apply(&base, &r, &row, false)?;
            }
            let mut pending = r;
            pending.status = "restoring".into();
            let store = db.lock().map_err(|_| "操作已完成，记录待核对")?;
            transition(&store, &pending, "restored", None)
                .map_err(|e| format!("操作已完成，记录待核对：{e}"))?;
            Ok(())
        }))
        .await?
}

#[cfg(test)]
async fn restore(state: &dyn InstallerHost, id: String) -> AppResult<()> {
    let row = {
        let db = state.db()?;
        load(&db, &id, "backup")?
    };
    let expected = permit(state, &row, false)?;
    execute_backup(state, id, false, expected).await
}

fn reconcile_one(state: &dyn InstallerHost, id: &str) -> AppResult<()> {
    let r = {
        let db = state.db()?;
        load(&db, id, "backup")?
    };
    let guard = state.install_locks().try_acquire(&r.app_id)?;
    let row = backup_scan(state, &r)?;
    let dir = lock_backup(state, &guard, &r, &row)?;
    {
        let db = state.db()?;
        backup_stamp(&db, &r, &row, &guard.app_revision(&r.app_id)?)?;
    }
    absent(Path::new(row.target.trim_matches('"')))?;
    let status = if let Some(dir) = dir {
        let _pins = files::private_dir(dir.from.parent().ok_or(STALE)?, false)?;
        match r.status.as_str() {
            "quarantine_pending"
                if absent(&dir.to).is_ok()
                    && files::directory(&dir.from, None)
                        .is_ok_and(|(hash, _)| hash == dir.expected) =>
            {
                Some("quarantined")
            }
            "restoring"
                if absent(&dir.from).is_ok()
                    && files::directory(&dir.to, None)
                        .is_ok_and(|(hash, _)| hash == dir.expected) =>
            {
                Some("restored")
            }
            _ => None,
        }
    } else {
        registry::reconciled_status(&base(state)?.join("registry"), &r, &row)?
    };
    if let Some(status) = status {
        let db = state.db()?;
        transition(&db, &r, status, None)?;
    }
    Ok(())
}

/// Reconcile only durable intent rows and never repeat the underlying OS
/// operation. A busy, inaccessible or altered target remains pending.
pub(in crate::installer) fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
    let mut cursor = String::new();
    for _ in 0..256 {
        let next: Option<String> = state.db()?.query_scalar_opt(
            "SELECT backup_id FROM backup_bindings
             WHERE backup_id>?1 AND status IN ('exported','restoring','quarantine_pending')
             ORDER BY backup_id LIMIT 1",
            [&cursor],
        )?;
        let Some(id) = next else {
            break;
        };
        let _ = reconcile_one(state, &id);
        cursor = id;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::TestInstallerHost;

    struct Fixture(String);
    impl Drop for Fixture {
        fn drop(&mut self) {
            // Construction requires a fresh HKCU disposition; never clean up a pre-existing key.
            assert!(self.0.starts_with(r"Software\YeZiFixture"));
            let _ = root(false).delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn only_exact_product_names_are_considered() {
        for bad in [
            "Windows",
            "Microsoft",
            "..",
            "AtlasTest.",
            r"AtlasTest\bad",
            "foo",
            "a:bcd",
            "WOW6432Node",
            "Programs",
        ] {
            assert!(!valid_name(bad));
        }
        assert!(locations("Atlas", Path::new(r"C:\Apps\AtlasTest.exe")).is_empty());
    }

    #[test]
    fn opening_requires_an_unchanged_live_directory_candidate() {
        fn fake_open(path: &Path) -> AppResult<bool> {
            assert!(path.is_dir());
            assert_eq!(fs::read(path.join("LICENSE"))?, b"fixture");
            Ok(true)
        }
        fn unexpected(_: &Path) -> AppResult<bool> {
            panic!("an invalid candidate reached the opener")
        }

        let temp = yezi_net::test_support::private_tempdir();
        let dir = temp.path().join("YeZiFixture");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("LICENSE"), b"fixture").unwrap();
        let exe = dir.join("YeZiFixture.exe");
        let state = TestInstallerHost::new(Database::open(temp.path().join("state.db")).unwrap());
        let operation = History {
            id: "test-removed".into(),
            app_id: "test/open-directory".into(),
            name: "YeZiFixture".into(),
            target: exe.to_string_lossy().into_owned(),
            created: 42,
            backup: None,
            status: "removed".into(),
            digest: None,
            installation_id: Some("test-instance".into()),
            version: Some("1".into()),
            size_bytes: None,
            can_restore: false,
            can_rescan: false,
            can_delete: false,
        };
        {
            let db = state.db().unwrap();
            db.exec_write(
                "INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES (?1,?2,?3,1,'uninstall','{}','removed')",
                params![operation.id,operation.app_id,operation.installation_id],
            ).unwrap();
            db.save_uninstall_history(
                &operation.id,
                "operation",
                &serde_json::to_string(&operation).unwrap(),
            )
            .unwrap();
        }
        let (hash, size) = files::directory(&dir, None).unwrap();
        let guard = state
            .install_locks()
            .try_acquire(&operation.app_id)
            .unwrap();
        let record = start_scan(
            &state,
            &guard,
            operation,
            vec![(dir.to_string_lossy().into_owned(), hex::encode(hash))],
        )
        .unwrap();
        drop(guard);
        let scan = scan_info(&record).unwrap();
        let mut plan = Plan {
            record: record.clone(),
            scan: scan.clone(),
            created: Instant::now(),
            entries: vec![
                (Target::Directory(dir.clone()), hash, size),
                (
                    Target::Registry {
                        machine: false,
                        key: r"Software\YeZiFixture".into(),
                    },
                    hash,
                    0,
                ),
            ],
        };
        let pending = &state.install_locks().leftovers.pending;
        pending
            .lock()
            .unwrap()
            .insert("review".into(), plan.clone());
        assert!(open_directory(&state, "review", 0, fake_open).unwrap());
        assert!(open_directory(&state, "review", 1, unexpected).is_err());
        assert!(open_directory(&state, "review", 2, unexpected).is_err());
        assert!(open_directory(&state, "unknown", 0, unexpected).is_err());

        fs::write(&exe, b"new main executable").unwrap();
        assert!(open_directory(&state, "review", 0, unexpected).is_err());
        fs::remove_file(exe).unwrap();
        {
            let db = state.db().unwrap();
            let mut updated = record.clone();
            let mut scan = scan.clone();
            scan.epoch = "other-preview".into();
            updated.digest = Some(serde_json::to_string(&scan).unwrap());
            db.durable(|| {
                policy::advance(
                    &db,
                    &record.id,
                    &serde_json::to_string(&record).unwrap(),
                    &serde_json::to_string(&updated).unwrap(),
                )
            })
            .unwrap();
            plan.record = updated;
            plan.scan = scan;
        }
        assert!(open_directory(&state, "review", 0, unexpected).is_err());
        pending.lock().unwrap().insert("new-review".into(), plan);
        assert!(open_directory(&state, "new-review", 0, fake_open).unwrap());
        fs::write(dir.join("LICENSE"), b"replacement bytes").unwrap();
        assert!(open_directory(&state, "new-review", 0, unexpected).is_err());
    }

    #[tokio::test]
    async fn same_name_is_read_only_and_restoration_invalidates_old_scans() {
        let temp = yezi_net::test_support::private_tempdir();
        let name = format!("YeZiFixture{}", random_id().unwrap());
        let key = format!(r"Software\{name}");
        let exe = temp.path().join(format!("{name}.exe"));
        let db = Database::open(temp.path().join("state.db")).unwrap();
        let mut state = TestInstallerHost::new(db);
        state.data_dir = Some(temp.path().to_owned());
        let before = capture(&name);
        let (k, disposition) = root(false).create_subkey(&key).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        let _owned = Fixture(key.clone());
        k.set_value("ExecutablePath", &exe.to_str().unwrap())
            .unwrap();
        k.set_value("Number", &42u32).unwrap();
        k.set_value("Long", &1234567890123456u64).unwrap();
        k.set_value("", &"应用测试").unwrap();
        k.set_value("Path", &"C:\\Other\\App.exe").unwrap();
        assert!(registry::product(&key, &exe).is_err());
        k.delete_value("Path").unwrap();
        let (snapshot, _) = registry::product(&key, &exe).unwrap();
        drop(k);
        let app: InstalledApp = serde_json::from_value(serde_json::json!({
            "app_id":"test/unique","app_name":name,"install_path":exe,
            "version":"1","installed_at":100,"install_method":"setup_exe",
            "asset_name":"","asset_sha256":""
        }))
        .unwrap();
        fs::write(&exe, "fixture").unwrap();
        let proof = attest(&before, &app, None);
        fs::remove_file(&exe).unwrap();
        let record = History {
            id: random_id().unwrap(),
            app_id: app.app_id.clone(),
            name: name.clone(),
            target: app.install_path.clone(),
            created: 42,
            backup: None,
            status: "removed".into(),
            digest: None,
            installation_id: Some("instance".into()),
            version: Some("1".into()),
            size_bytes: None,
            can_restore: false,
            can_rescan: false,
            can_delete: false,
        };
        let (_, readonly) = collect(Plan {
            record: record.clone(),
            scan: Scan {
                operation: record.id.clone(),
                epoch: String::new(),
                revision: 0,
                stamp: String::new(),
                evidence: vec![],
                recovery_only: vec![],
            },
            created: Instant::now(),
            entries: vec![],
        });
        assert!(readonly
            .iter()
            .any(|c| c.target == format!(r"HKCU\{key}") && !c.can_clean));
        {
            let db = state.db().unwrap();
            db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES(?1,?2,'instance',1,'uninstall','{}','removed')",params![record.id,record.app_id]).unwrap();
            db.save_uninstall_history(
                &record.id,
                "operation",
                &serde_json::to_string(&record).unwrap(),
            )
            .unwrap();
        }
        let guard = state.install_locks().try_acquire(&record.app_id).unwrap();
        let id = record.id.clone();
        let Outcome::Done { items, token, .. } =
            guard.scope(scan(&state, app, record, Some(proof))).await
        else {
            panic!()
        };
        drop(guard);
        assert_eq!(items, vec![format!(r"HKCU\{key}")]);
        let Outcome::Done { token: next, .. } = rescan(&state, id.clone()).await.unwrap() else {
            panic!()
        };
        assert!(clean(&state, token, vec![0]).await.is_err());
        let report = clean(&state, next.clone(), vec![0, 0]).await.unwrap();
        assert!(report.failed.is_empty(), "{report:?}");
        assert_eq!(report.cleaned, items);
        assert!(clean(&state, next, vec![0]).await.is_err());
        let backup = super::super::history(&state)
            .unwrap()
            .into_iter()
            .find(|r| r.backup.is_some())
            .unwrap();
        let path = PathBuf::from(backup.backup.as_ref().unwrap());
        assert!(path.starts_with(temp.path()));
        for file in [path.clone(), path.with_file_name("manifest.json")] {
            let bytes = fs::read(&file).unwrap();
            fs::write(&file, b"tamper").unwrap();
            assert!(restore(&state, backup.id.clone()).await.is_err());
            assert!(root(false).open_subkey(&key).is_err());
            fs::write(&file, &bytes).unwrap();
        }
        restore(&state, backup.id.clone()).await.unwrap();
        assert_eq!(registry::product(&key, &exe).unwrap().0, snapshot);
        assert!(restore(&state, backup.id).await.is_err());
        let Outcome::Done {
            items, read_only, ..
        } = rescan(&state, id).await.unwrap()
        else {
            panic!()
        };
        assert!(items.is_empty());
        assert!(read_only.contains(&format!(r"HKCU\{key}")));
    }
}
