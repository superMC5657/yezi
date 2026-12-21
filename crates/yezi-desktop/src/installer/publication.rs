//! Durable two-phase publication for objects that YeZi can move back without
//! invoking an installer. The SQLite status is authoritative; filesystem
//! evidence decides whether an uncommitted switch can safely be reversed.
use super::{
    blocking_io::{FileAccess, FileContext},
    coordination, portable, single_file, InstallerHost,
};
use crate::AppResult;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use yezi_db::Database;
use yezi_model::models::InstalledApp;

const KIND: &str = "install_publication";
const COMMITTING: &str = "publishing";
const COMMITTED: &str = "published";
const ROLLED_BACK: &str = "publication_rolled_back";
const UNSAFE: &str = "安装切换身份待核对，暂不移动程序或恢复材料";

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) enum Object {
    Portable,
    Bundle,
    AppImage,
}

impl Object {
    fn backup_names(self) -> (&'static str, &'static str) {
        match self {
            Self::Portable => (".yezi-portable-recovery-", "previous"),
            Self::Bundle => (".yezi-bundle-recovery-", "previous.app"),
            Self::AppImage => (".yezi-appimage-recovery-", "previous.AppImage"),
        }
    }

    pub(super) fn proof(self, path: &Path) -> Result<String, String> {
        match self {
            Self::AppImage => single_file::proof(path),
            Self::Portable | Self::Bundle => tree_proof(path, matches!(self, Self::Bundle), false),
        }
    }

    pub(super) fn prepare(self, staged: &Path) -> Result<String, String> {
        match self {
            // AppImage file bytes are already synced by its staging writer.
            Self::AppImage => self.proof(staged),
            Self::Portable | Self::Bundle => tree_proof(staged, matches!(self, Self::Bundle), true),
        }
    }

    fn relocate(self, from: &Path, to: &Path, expected: &str) -> AppResult<()> {
        match self {
            Self::AppImage => super::protected::relocate(from, to, expected),
            Self::Portable | Self::Bundle => {
                single_file::checked_dir(to.parent().ok_or(UNSAFE)?)?;
                if self.proof(from)? != expected {
                    return Err(UNSAFE.into());
                }
                portable::move_directory_without_replacement(from, to)?;
                portable::sync_rename_parents(from, to)?;
                if self.proof(to)? != expected {
                    return Err(UNSAFE.into());
                }
                Ok(())
            }
        }
    }
}

const MAX_TREE_NODES: usize = 1_000_000;

/// Fingerprint of a directory tree from names, file sizes, modification times
/// and object IDs. A same-volume rename keeps it; reading file contents is not
/// needed to tell the parked original from the new tree after a crash.
fn tree_proof(root: &Path, links: bool, sync: bool) -> Result<String, String> {
    #[cfg(unix)]
    fn sync_file(path: &Path, directory: bool) -> std::io::Result<()> {
        use rustix::fs::{open, Mode, OFlags};
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        if directory {
            flags |= OFlags::DIRECTORY;
        }
        open(path, flags, Mode::empty()).and_then(rustix::fs::fsync)?;
        Ok(())
    }
    #[cfg(not(unix))]
    fn sync_file(_: &Path, _: bool) -> std::io::Result<()> {
        // Windows rename is requested with write-through; a read-only handle
        // does not confer FlushFileBuffers access.
        Ok(())
    }
    fn add(
        root: &Path,
        path: &Path,
        links: bool,
        sync: bool,
        depth: usize,
        nodes: &mut usize,
        hash: &mut Sha256,
    ) -> Result<(), String> {
        let string = |e: io::Error| e.to_string();
        *nodes += 1;
        if depth > 128 || *nodes > MAX_TREE_NODES {
            return Err("安装目录超出恢复校验限制".into());
        }
        // Symlinks and junctions are neither files nor directories here.
        let meta = fs::symlink_metadata(path).map_err(string)?;
        let rel = path.strip_prefix(root).map_err(|_| UNSAFE)?;
        let identity = if meta.is_dir() {
            single_file::checked_dir(path)?;
            (1, coordination::identity(path).map_err(string)?)
        } else if meta.is_file() {
            if sync {
                sync_file(path, false).map_err(string)?;
            }
            (2, single_file::observe(path)?)
        } else if links && meta.file_type().is_symlink() {
            let target = fs::read_link(path).map_err(string)?;
            (
                3,
                serde_json::to_string(&target).map_err(|e| e.to_string())?,
            )
        } else {
            return Err(UNSAFE.into());
        };
        let record = serde_json::to_vec(&(rel, &identity)).map_err(|e| e.to_string())?;
        hash.update((record.len() as u64).to_le_bytes());
        hash.update(record);
        if meta.is_dir() {
            let mut children = vec![];
            for entry in fs::read_dir(path).map_err(string)? {
                if children.len() + *nodes >= MAX_TREE_NODES {
                    return Err("安装目录超出恢复校验限制".into());
                }
                children.push(entry.map_err(string)?.path());
            }
            children.sort_unstable();
            for child in children {
                add(root, &child, links, sync, depth + 1, nodes, hash)?;
            }
            if sync {
                sync_file(path, true).map_err(string)?;
            }
            if coordination::identity(path).map_err(string)? != identity.1 {
                return Err(UNSAFE.into());
            }
        }
        Ok(())
    }
    single_file::checked_dir(root)?;
    let mut hash = Sha256::new();
    add(root, root, links, sync, 0, &mut 0, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

#[derive(Serialize, Deserialize)]
struct Old {
    row: InstalledApp,
    instance: String,
    generation: i64,
    proof: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    path: PathBuf,
    proof: String,
    history_id: String,
    slot_identity: String,
}

#[derive(Serialize, Deserialize)]
struct Shortcut {
    path: PathBuf,
    program: PathBuf,
    proof: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Prepared {
    revision: i64,
    replaces_instance: bool,
    kind: Object,
    parent_identity: String,
    target: PathBuf,
    new: String,
    old: Option<Old>,
    backup: Option<Backup>,
    shortcut: Option<Shortcut>,
}

impl Prepared {
    fn committed_revision(&self) -> Option<i64> {
        // An explicit install replacing a prior management record has a
        // delete tombstone followed by insertion; an update bumps once.
        self.revision
            .checked_add(if self.replaces_instance && self.old.is_some() {
                2
            } else {
                1
            })
    }

    fn owns_install_path(&self, path: &Path) -> bool {
        match self.kind {
            Object::Portable => path != self.target && path.starts_with(&self.target),
            Object::Bundle | Object::AppImage => path == self.target,
        }
    }

    fn still_previous(&self, db: &Database, app: &str) -> rusqlite::Result<bool> {
        let current = db.get_managed_record(app)?;
        let binding = db.installation(app).optional()?;
        Ok(match (&self.old, current, binding) {
            (None, None, None) => db.installation_revision(app)? == self.revision,
            (Some(old), Some(row), Some(binding)) => {
                old.row == row
                    && old.instance == binding.installation_id
                    && old.generation == binding.generation
                    && old.proof == binding.file_proof
            }
            _ => false,
        })
    }

    fn validate(&self, id: &str) -> AppResult<&Path> {
        let parent = self.target.parent().ok_or(UNSAFE)?;
        single_file::checked_dir(parent)?;
        if !valid_id(id)
            || self.new.is_empty()
            || coordination::identity(parent)? != self.parent_identity
        {
            return Err(UNSAFE.into());
        }
        if let Some(backup) = &self.backup {
            let (prefix, leaf) = self.kind.backup_names();
            let slot = backup.path.parent().ok_or(UNSAFE)?;
            if (present(slot)?
                && (single_file::checked_dir(slot).is_err()
                    || coordination::identity(slot)? != backup.slot_identity))
                || slot.parent() != Some(parent)
                || !slot.file_name().and_then(|s| s.to_str()).is_some_and(|s| {
                    s.strip_prefix(prefix).is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
                    })
                })
                || backup.path.file_name() != Some(std::ffi::OsStr::new(leaf))
                || !valid_id(&backup.history_id)
                || self.old.as_ref().is_none_or(|old| {
                    old.proof.is_none() || !self.owns_install_path(Path::new(&old.row.install_path))
                })
                || slot == self.target
            {
                return Err(UNSAFE.into());
            }
        }
        Ok(parent)
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 48 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

#[derive(Clone)]
pub(super) struct Publication {
    id: String,
    app: String,
    revision: i64,
    replaces_instance: bool,
    db: Arc<Mutex<Database>>,
    desktop: Option<(PathBuf, String)>,
}

pub(super) struct Proven<'a> {
    pub kind: Object,
    pub target: &'a Path,
    pub new: String,
    pub backup: Option<(&'a Path, String, String)>,
    pub shortcut: Option<(PathBuf, PathBuf)>,
}

impl Publication {
    pub(super) fn new(
        state: &dyn InstallerHost,
        app: &str,
        revision: i64,
        replaces_instance: bool,
        desktop: Option<(PathBuf, String)>,
    ) -> AppResult<Self> {
        Ok(Self {
            id: super::review::random_id()?,
            app: app.to_owned(),
            revision,
            replaces_instance,
            db: state.history_db().ok_or("缺少恢复数据库")?,
            desktop,
        })
    }

    pub(super) fn shortcut_for(&self, program: &Path) -> Option<(PathBuf, PathBuf)> {
        let (desktop, name) = self.desktop.as_ref()?;
        let path = super::paths::desktop_shortcut_path(desktop, name, program)?;
        Some((path, program.to_owned()))
    }

    fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        self.db.lock().map_err(|_| "恢复数据库不可用".into())
    }

    pub(super) fn begin(
        &self,
        proven: Proven<'_>,
        previous: impl FnOnce(&Database) -> rusqlite::Result<()>,
    ) -> AppResult<()> {
        let parent = proven.target.parent().ok_or(UNSAFE)?;
        let parent_identity = coordination::identity(parent)?;
        let backup = proven
            .backup
            .map(|(path, proof, history_id)| {
                Ok::<_, crate::AppError>(Backup {
                    path: path.to_owned(),
                    slot_identity: coordination::identity(path.parent().ok_or(UNSAFE)?)?,
                    proof,
                    history_id,
                })
            })
            .transpose()?;
        let db = self.db()?;
        db.durable(|| {
            if db.installation_revision(&self.app)? != self.revision {
                return Err(rusqlite::Error::InvalidQuery);
            }
            let old = db.get_managed_record(&self.app)?.map(|row| {
                let binding = db.installation(&self.app)?;
                Ok::<_, rusqlite::Error>(Old {
                    row,
                    instance: binding.installation_id,
                    generation: binding.generation,
                    proof: binding.file_proof,
                })
            }).transpose()?;
            let (instance, generation) = old.as_ref().map_or(
                (self.id.as_str(), 0),
                |old| (old.instance.as_str(), old.generation),
            );
            if backup.is_some() && old.is_none() {
                return Err(rusqlite::Error::InvalidQuery);
            }
            let (instance, generation) = (instance.to_owned(), generation);
            let prepared = Prepared {
                revision: self.revision,
                replaces_instance: self.replaces_instance,
                kind: proven.kind,
                parent_identity,
                target: proven.target.to_owned(),
                new: proven.new,
                old,
                backup,
                shortcut: proven.shortcut.map(|(path, program)| Shortcut { path, program, proof: None }),
            };
            previous(&db)?;
            db.exec_write(
                "INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![self.id, self.app, instance, generation, KIND, encode(&prepared)?, COMMITTING],
            )?;
            Ok(())
        })?;
        drop(db);
        #[cfg(all(test, target_os = "linux"))]
        test_crash_at("before-switch");
        Ok(())
    }

    pub(super) fn finish(
        &self,
        db: &Database,
        app: &InstalledApp,
        shortcut: Option<(&Path, &str)>,
    ) -> rusqlite::Result<()> {
        let (status, raw) =
            load(db, &self.id, &self.app)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        if status != COMMITTING || app.app_id != self.app {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let plan = decode(&raw)?;
        let instance = db.installation(&self.app)?;
        if plan.committed_revision() != Some(db.installation_revision(&self.app)?)
            || !plan.owns_install_path(Path::new(&app.install_path))
            || (plan.backup.is_some()
                && plan.old.as_ref().is_none_or(|old| {
                    old.instance != instance.installation_id
                        || old.generation.checked_add(1) != Some(instance.generation)
                }))
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if let Some((link, file_proof)) = shortcut {
            let expected = plan.shortcut.ok_or(rusqlite::Error::InvalidQuery)?;
            if expected.path != link
                || expected.program != Path::new(&app.install_path)
                || expected.proof.as_deref() != Some(file_proof)
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            db.exec_write(
                "INSERT INTO desktop_shortcuts(installation_id,path,target,proof) VALUES(?1,?2,?3,?4)",
                params![instance.installation_id, link.to_str().ok_or(rusqlite::Error::InvalidQuery)?, app.install_path, file_proof],
            )?;
        }
        if db.exec_write(
            "UPDATE lifecycle_operations SET status=?1,installation_id=?2,generation=?3 WHERE id=?4 AND status=?5",
            params![COMMITTED, instance.installation_id, instance.generation, self.id, COMMITTING],
        )? != 1
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    pub(super) fn committed(&self, app: &InstalledApp) -> AppResult<bool> {
        let db = self.db()?;
        let mut persisted = app.clone();
        persisted.icon = None;
        persisted.icon_bg = None;
        let Some((status, raw)) = load(&db, &self.id, &self.app)? else {
            return Ok(false);
        };
        Ok(status == COMMITTED
            && decode(&raw)?.committed_revision() == Some(db.installation_revision(&self.app)?)
            && db.get_managed_record(&self.app)?.as_ref() == Some(&persisted))
    }

    #[cfg(windows)]
    pub(super) fn publish_shortcut(&self, name: &str) -> AppResult<Option<(PathBuf, String)>> {
        self.publish_shortcut_with(|path, program| {
            let staged = super::paths::prepare_desktop_shortcut(path, name, program)?;
            Some((staged.proof.clone(), move || staged.publish()))
        })
    }

    #[cfg(any(test, windows))]
    fn publish_shortcut_with<P>(
        &self,
        prepare: impl FnOnce(&Path, &Path) -> Option<(String, P)>,
    ) -> AppResult<Option<(PathBuf, String)>>
    where
        P: FnOnce() -> AppResult<()>,
    {
        let loaded = {
            let db = self.db()?;
            load(&db, &self.id, &self.app)?
        };
        let Some((status, raw)) = loaded else {
            return Ok(None);
        };
        if status != COMMITTING {
            return Err(UNSAFE.into());
        }
        let mut plan = decode(&raw)?;
        let Some(link) = plan.shortcut.as_mut() else {
            return Ok(None);
        };
        let Some((proof, publish)) = prepare(&link.path, &link.program) else {
            return Ok(None);
        };
        let path = link.path.clone();
        link.proof = Some(proof.clone());
        {
            let db = self.db()?;
            db.durable(|| record_shortcut_proof(&db, &self.id, &raw, &plan))?;
        }
        // An optional shortcut failure must not prevent application install.
        // If a failed move nevertheless published our exact file, account for it.
        if let Err(error) = publish() {
            log::warn!("无法创建桌面快捷方式：{error}");
            if single_file::proof(&path).as_deref().ok() != Some(proof.as_str()) {
                return Ok(None);
            }
        }
        Ok(Some((path, proof)))
    }
}

fn encode(plan: &Prepared) -> rusqlite::Result<String> {
    serde_json::to_string(plan).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn decode(raw: &str) -> rusqlite::Result<Prepared> {
    serde_json::from_str(raw).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn load(db: &Database, id: &str, app: &str) -> rusqlite::Result<Option<(String, String)>> {
    db.install_publication_state(id, app)
}

#[cfg(any(test, windows))]
fn record_shortcut_proof(
    db: &Database,
    id: &str,
    old: &str,
    plan: &Prepared,
) -> rusqlite::Result<()> {
    if db.exec_write(
        "UPDATE lifecycle_operations SET snapshot=?1 WHERE id=?2 AND status=?3 AND snapshot=?4",
        params![encode(plan)?, id, COMMITTING, old],
    )? != 1
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

fn present(path: &Path) -> AppResult<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn verifies(kind: Object, path: &Path, proof: &str) -> bool {
    kind.proof(path).as_deref().ok() == Some(proof)
}

fn undo(
    state: &(impl FileAccess + ?Sized),
    desktop: Option<&Path>,
    guard: &coordination::InstallLockGuard,
    app: &str,
    id: &str,
) -> AppResult<()> {
    let loaded = {
        let db = state.file_db()?;
        load(&db, id, app)?
    };
    let Some((status, raw)) = loaded else {
        return Ok(());
    };
    if status != COMMITTING {
        // In particular a later revision is not reason to reverse Committed.
        return Ok(());
    }
    let plan = decode(&raw)?;
    let parent = plan.validate(id)?;
    guard.lock_path(&plan.target)?;
    super::protected::owned(state, app, &plan.target)?;
    let unchanged = || -> AppResult<bool> {
        let db = state.file_db()?;
        Ok(
            load(&db, id, app)?.is_some_and(|(s, snapshot)| s == COMMITTING && snapshot == raw)
                && plan.still_previous(&db, app)?,
        )
    };
    if !unchanged()? {
        return Err(UNSAFE.into());
    }

    let rejected = parent.join(format!(".yezi-install-rejected-{id}"));
    let live = present(&plan.target)?;
    let old_live = live
        && plan
            .backup
            .as_ref()
            .is_some_and(|old| verifies(plan.kind, &plan.target, &old.proof));
    let ready_backup = if let Some(old) = &plan.backup {
        if present(&old.path)? {
            if old_live || !verifies(plan.kind, &old.path, &old.proof) {
                return Err(UNSAFE.into());
            }
            Some(old)
        } else if old_live {
            None
        } else {
            return Err(UNSAFE.into());
        }
    } else {
        None
    };
    if live && !old_live {
        if !verifies(plan.kind, &plan.target, &plan.new) || !unchanged()? {
            return Err(UNSAFE.into());
        }
        // Preserve even a now-unlinked version: a running program can still
        // write through an open handle. No recursive delete of a live tree.
        plan.kind.relocate(&plan.target, &rejected, &plan.new)?;
    }
    if let Some(old) = ready_backup {
        if !unchanged()? {
            return Err(UNSAFE.into());
        }
        plan.kind.relocate(&old.path, &plan.target, &old.proof)?;
    }
    if let Some(old) = &plan.backup {
        let slot = old.path.parent().ok_or(UNSAFE)?;
        match fs::remove_dir(slot) {
            Ok(()) => portable::sync_rename_parents(slot, &plan.target)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(link) = &plan.shortcut {
        if let Some(proof) = &link.proof {
            let desktop = desktop.ok_or(UNSAFE)?;
            if link.path.parent() != Some(desktop)
                || !link
                    .path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                || !link.program.starts_with(&plan.target)
            {
                return Err(UNSAFE.into());
            }
            let parked = desktop.join(format!(".yezi-rejected-{id}.lnk"));
            if present(&link.path)? && single_file::proof(&link.path).as_deref().ok() == Some(proof)
            {
                // If a different shortcut now occupies this path, leave it alone.
                super::protected::relocate(&link.path, &parked, proof)?;
            }
            if present(&parked)? && single_file::proof(&parked).as_deref().ok() == Some(proof) {
                fs::remove_file(&parked)?;
                portable::sync_rename_parents(&parked, &link.path)?;
            }
        }
    }
    let db = state.file_db()?;
    db.durable(|| {
        if !plan.still_previous(&db, app)?
            || db.exec_write(
                "UPDATE lifecycle_operations SET status=?1 WHERE id=?2 AND status=?3 AND snapshot=?4",
                params![ROLLED_BACK, id, COMMITTING, raw],
            )? != 1
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if let Some(old) = &plan.backup {
            db.exec_write(
                "DELETE FROM uninstall_history WHERE id=?1 AND kind='previous'
                 AND json_extract(detail,'$.status')='needs_review'",
                [&old.history_id],
            )?;
        }
        Ok(())
    })?;
    // The rejected new version is YeZi's own staged copy; the original is
    // back in place, so nothing of the user's is kept there.
    if present(&rejected)? && verifies(plan.kind, &rejected, &plan.new) {
        if let Err(error) = super::protected::remove_tree(&rejected) {
            log::warn!(target: "installer", "rejected version {} not removed: {error}", rejected.display());
        }
    }
    Ok(())
}

pub(super) fn reconcile_app(
    state: &dyn InstallerHost,
    guard: &coordination::InstallLockGuard,
    app: &str,
) -> AppResult<()> {
    let ids = state.db()?.pending_install_publications(app)?;
    for id in ids {
        undo(state, state.desktop_dir().as_deref(), guard, app, &id)?;
    }
    Ok(())
}

pub(super) async fn reconcile_app_async(
    state: &dyn InstallerHost,
    guard: &coordination::InstallLockGuard,
    app: &str,
) -> AppResult<()> {
    let ids = state.db()?.pending_install_publications(app)?;
    if ids.is_empty() {
        return Ok(());
    }
    let access = FileContext::capture(state)?;
    let desktop = state.desktop_dir();
    let guard = guard.clone();
    let app = app.to_owned();
    super::run_blocking(move || {
        for id in ids {
            undo(&access, desktop.as_deref(), &guard, &app, &id)?;
        }
        Ok(())
    })
    .await?
}

pub(super) fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
    let apps = state.db()?.apps_with_pending_publications()?;
    for app in apps {
        let result = state
            .install_locks()
            .try_acquire(&app)
            .map_err(crate::AppError::from)
            .and_then(|guard| reconcile_app(state, &guard, &app));
        if let Err(error) = result {
            log::warn!("安装切换未能自动恢复 {app}：{error}");
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn test_crash_at(point: &str) {
    if std::env::var("YEZI_TEST_PUBLICATION_CRASH").as_deref() == Ok(point) {
        // Kill only this isolated test child; no Rust destructor can run.
        // The parent opens the same SQLite/FS state through startup recovery.
        use rustix::process::{getpid, kill_process, Signal};
        kill_process(getpid(), Signal::KILL).unwrap();
        unreachable!("SIGKILL returned to the test child");
    }
}

#[cfg(test)]
#[path = "publication_tests.rs"]
mod tests;
