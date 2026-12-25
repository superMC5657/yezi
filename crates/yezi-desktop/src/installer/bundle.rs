//! Identify and quarantine the exact application bundle. The registered path
//! and a bundle's name are not, by themselves, authority to move an object.
use crate::AppResult;
use rustix::{
    fs::{openat, renameat_with, statat, AtFlags, Mode, OFlags, RenameFlags, CWD},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{File, Metadata},
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
use yezi_model::models::InstalledApp;

const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const FILE: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);
const MAX_INFO: u64 = 8 * 1024 * 1024;
const MAX_EXECUTABLE: u64 = 512 * 1024 * 1024;

pub(super) fn prove_for_installer(
    _state: &(impl super::blocking_io::FileAccess + ?Sized),
    app: &InstalledApp,
) -> AppResult<String> {
    #[cfg(test)]
    if let Some(root) = _state.file_bundle_root() {
        return prove_in(app, &[root.to_owned()]);
    }
    prove_in(app, &update_roots(Some(app)))
}

/// The preview checks permission without creating a probe file. The actual
/// installer separately rechecks permissions at the place where it writes.
#[cfg(any(target_os = "macos", test))]
pub(super) fn check_update_parent(path: &Path) -> AppResult<()> {
    use rustix::fs::{accessat, Access};
    let parent = path.parent().ok_or("缺少应用程序安装目录")?;
    let dir = walk(parent)?;
    if dir.metadata()?.mode() & 0o222 == 0
        || accessat(
            &dir,
            ".",
            Access::WRITE_OK | Access::EXEC_OK,
            AtFlags::EACCESS,
        )
        .is_err()
    {
        return Err(format!("原应用程序包的父目录不可写：{}", parent.display()).into());
    }
    Ok(())
}

/// Deletes the exact bundle. It is first renamed into a private directory
/// beside it (same volume, verified like any other move) and then removed,
/// so a half-deleted bundle never stays at the registered path.
#[cfg(target_os = "macos")]
pub(super) fn remove(app: &InstalledApp, expected: &str) -> AppResult<()> {
    let src = Path::new(&app.install_path);
    let parent = src.parent().ok_or("缺少应用程序包目录")?;
    let name = src.file_name().ok_or("缺少应用程序包名")?;
    let stage = super::protected::private_builder()
        .prefix(".yezi-removing-")
        .tempdir_in(parent)
        .map_err(|e| format!("无法准备删除应用程序包：{e}"))?
        .keep();
    if let Err(error) = isolate_in(app, expected, &stage.join(name), &allowed_roots(), true) {
        // Non-recursive: cleans up if the move never happened or rolled back,
        // and preserves the recovery copy when rollback also failed.
        let _ = std::fs::remove_dir(&stage);
        return Err(error);
    }
    super::protected::remove_dir_tree(&stage)
        .map_err(|e| format!("应用程序包已移出原位置，但未能删除：{e}").into())
}

fn allowed_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = super::paths::user_home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

// An explicitly imported, update-only bundle may live in a user-owned directory
// below HOME. This never adds the directory to uninstall's allowed roots.
fn update_roots(app: Option<&InstalledApp>) -> Vec<PathBuf> {
    let mut roots = allowed_roots();
    if let (Some(app), Some(home)) = (app, super::paths::user_home_dir()) {
        if let Some(root) = user_update_root(app, &home) {
            roots.push(root);
        }
    }
    roots
}
fn user_update_root(app: &InstalledApp, home: &Path) -> Option<PathBuf> {
    if app.install_scope != Some(yezi_model::models::InstallScope::ExternalInplace) {
        return None;
    }
    let path = Path::new(&app.install_path);
    bundle_name(path).ok()?;
    let parent = path.parent()?;
    if !home.is_absolute()
        || !parent.starts_with(home)
        || super::plan::detect_external_pm(path, None).is_some()
    {
        return None;
    }
    let uid = rustix::process::geteuid().as_raw();
    for p in parent.ancestors().take_while(|p| p.starts_with(home)) {
        let m = walk(p).ok()?.metadata().ok()?;
        if m.uid() != uid || m.mode() & 0o022 != 0 {
            return None;
        }
    }
    Some(parent.to_owned())
}

fn read_error(e: Errno) -> crate::AppError {
    io::Error::from(e).into()
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Object {
    dev: u64,
    ino: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    born: SystemTime,
}

impl Object {
    fn from_metadata(meta: &Metadata) -> io::Result<Self> {
        Ok(Self {
            dev: meta.dev(),
            ino: meta.ino(),
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode(),
            born: meta.created()?,
        })
    }

    fn opened(file: &File) -> io::Result<Self> {
        Self::from_metadata(&file.metadata()?)
    }
}

#[derive(PartialEq, Eq, Serialize)]
struct Regular {
    object: Object,
    bytes: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Regular {
    fn read(file: &File, maximum: u64, executable: bool) -> AppResult<Self> {
        let m = file.metadata()?;
        let uid = rustix::process::geteuid().as_raw();
        if !m.is_file()
            || m.len() == 0
            || m.len() > maximum
            || m.nlink() != 1
            || (m.uid() != uid && m.uid() != 0)
            || m.mode() & 0o6022 != 0
            || (executable && m.mode() & 0o111 == 0)
        {
            return Err("应用程序包内文件身份或权限不可信".into());
        }
        Ok(Self {
            object: Object::from_metadata(&m)?,
            bytes: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

#[derive(PartialEq, Eq, Serialize)]
struct Snapshot {
    bundle: Object,
    contents: Object,
    macos: Object,
    entry: String,
    // Recorded separately in the receipt; see `same_bundle`.
    #[serde(skip)]
    product: Option<String>,
    info: Regular,
    executable: Regular,
    info_sha256: String,
    executable_sha256: String,
}

fn walk(path: &Path) -> AppResult<File> {
    if !path.is_absolute() {
        return Err("应用程序包所在目录必须是本地绝对路径".into());
    }
    let mut dir = File::from(openat(CWD, "/", DIR, Mode::empty()).map_err(read_error)?);
    for c in path.components() {
        match c {
            Component::RootDir => (),
            Component::Normal(name) => {
                dir = File::from(openat(&dir, name, DIR, Mode::empty()).map_err(read_error)?);
            }
            _ => return Err("应用程序包路径不规范".into()),
        }
    }
    Ok(dir)
}

fn trusted_dir(dir: &File, private: bool) -> AppResult<Object> {
    let id = Object::opened(dir)?;
    let user = rustix::process::geteuid().as_raw();
    let unsafe_access = if private {
        id.uid != user || id.mode & 0o077 != 0
    } else {
        (id.uid != user && id.uid != 0) || id.mode & 0o002 != 0
    };
    if unsafe_access {
        return Err("应用程序包目录不归本用户或系统管理".into());
    }
    Ok(id)
}

fn bundle_name(path: &Path) -> AppResult<&OsStr> {
    let Some(name) = path.file_name() else {
        return Err("缺少应用程序包名称".into());
    };
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        && name
            .to_str()
            .is_some_and(super::single_file::safe_component)
    {
        Ok(name)
    } else {
        Err("目标不是有效 .app 应用程序包".into())
    }
}

fn source<'a>(app: &'a InstalledApp, roots: &[PathBuf]) -> AppResult<(&'a Path, File, Object)> {
    let path = Path::new(&app.install_path);
    bundle_name(path)?;
    let root = path.parent().ok_or("缺少应用程序包父目录")?;
    if !roots.iter().any(|r| r == root) || super::plan::detect_external_pm(path, None).is_some() {
        return Err("应用程序包不在可信应用根内或由外部包管理器管理".into());
    }
    let dir = walk(root)?;
    let id = trusted_dir(&dir, false)?;
    Ok((path, dir, id))
}

fn entry_from_meta(meta: &yezi_scanner::macos::MacBundleMeta) -> Option<String> {
    yezi_scanner::macos::verified_main_name(meta)
        .filter(|n| super::single_file::safe_component(n))
        .map(str::to_owned)
}

fn same_dir(parent: &File, name: &OsStr, expected: &Object) -> AppResult<bool> {
    let opened = File::from(openat(parent, name, DIR, Mode::empty()).map_err(read_error)?);
    Ok(Object::opened(&opened)? == *expected)
}

fn inspect(parent: &File, name: &OsStr, volume: u64) -> AppResult<Snapshot> {
    let dir = |base: &File, name: &OsStr| -> AppResult<File> {
        Ok(File::from(
            openat(base, name, DIR, Mode::empty()).map_err(read_error)?,
        ))
    };
    let file = |base: &File, name: &OsStr| -> AppResult<File> {
        Ok(File::from(
            openat(base, name, FILE, Mode::empty()).map_err(read_error)?,
        ))
    };
    let bundle = dir(parent, name)?;
    let contents = dir(&bundle, OsStr::new("Contents"))?;
    let macos = dir(&contents, OsStr::new("MacOS"))?;
    let bundle_id = trusted_dir(&bundle, false)?;
    let contents_id = trusted_dir(&contents, false)?;
    let macos_id = trusted_dir(&macos, false)?;

    let info_name = OsStr::new("Info.plist");
    let info = file(&contents, info_name)?;
    let info_id = Regular::read(&info, MAX_INFO, false)?;
    let mut bytes = Vec::new();
    (&info).take(MAX_INFO + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != info_id.bytes {
        return Err("应用程序包描述文件已变化".into());
    }
    let meta = yezi_scanner::macos::parse_info_plist(&bytes).ok_or("应用程序包描述无效")?;
    let entry = entry_from_meta(&meta).ok_or("应用程序包缺少可核实的主程序描述")?;
    let main = file(&macos, OsStr::new(&entry))?;
    let main_id = Regular::read(&main, MAX_EXECUTABLE, true)?;
    let mut hash = Sha256::new();
    let n = io::copy(&mut (&main).take(main_id.bytes + 1), &mut hash)?;
    if n != main_id.bytes
        || Regular::read(&main, MAX_EXECUTABLE, true)? != main_id
        || Regular::read(&file(&macos, OsStr::new(&entry))?, MAX_EXECUTABLE, true)? != main_id
        || Regular::read(&info, MAX_INFO, false)? != info_id
        || Regular::read(&file(&contents, info_name)?, MAX_INFO, false)? != info_id
        || !same_dir(&contents, OsStr::new("MacOS"), &macos_id)?
        || !same_dir(&bundle, OsStr::new("Contents"), &contents_id)?
        || !same_dir(parent, name, &bundle_id)?
        || [
            bundle_id.dev,
            contents_id.dev,
            macos_id.dev,
            info_id.object.dev,
            main_id.object.dev,
        ]
        .iter()
        .any(|dev| *dev != volume)
    {
        return Err("应用程序包内容已变化或横跨多个卷".into());
    }

    Ok(Snapshot {
        bundle: bundle_id,
        contents: contents_id,
        macos: macos_id,
        entry,
        product: meta.identifier,
        info: info_id,
        executable: main_id,
        info_sha256: hex::encode(Sha256::digest(&bytes)),
        executable_sha256: hex::encode(hash.finalize()),
    })
}

fn receipt(app: &InstalledApp, root: &Object, snapshot: &Snapshot) -> AppResult<String> {
    receipt_for(&app.app_id, &app.install_path, root, snapshot)
}

fn receipt_for(app_id: &str, path: &str, root: &Object, snapshot: &Snapshot) -> AppResult<String> {
    Ok(serde_json::to_string(&(
        2,
        app_id,
        path,
        root,
        snapshot,
        &snapshot.product,
    ))?)
}

fn valid_identifier(id: Option<&str>) -> Option<&str> {
    id.filter(|id| {
        !id.is_empty()
            && id.len() <= 255
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    })
}

#[derive(Deserialize)]
struct ReceiptEntry {
    entry: String,
    #[serde(default)]
    info_sha256: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredBundleReceipt {
    V2(u32, String, String, Object, ReceiptEntry, Option<String>),
    V1(u32, String, String, Object, ReceiptEntry),
}

/// Whether the bundle now at the registered path is the one the receipt was
/// issued for. Apps update themselves (Sparkle replaces the whole bundle), so
/// the exact snapshot is not required: the same app id, path, trusted parent
/// directory and main program name with the same `CFBundleIdentifier` is the
/// same product. For legacy V1 receipts (which did not store a bundle
/// identifier), destructive removal (`strict_v1 = true`) requires the recorded
/// `Info.plist` digest to match, while non-destructive upgrades rely on
/// publisher continuity and promote the receipt to V2.
fn same_bundle(
    expected: &str,
    app: &InstalledApp,
    root: &Object,
    current: &Snapshot,
    strict_v1: bool,
) -> AppResult<bool> {
    if expected == receipt(app, root, current)? {
        return Ok(true);
    }
    let Ok(parsed) = serde_json::from_str::<StoredBundleReceipt>(expected) else {
        return Ok(false);
    };
    let Some(id) = valid_identifier(current.product.as_deref()) else {
        return Ok(false);
    };
    let (app_id, install_path, recorded_root, recorded_entry, product_matches) = match parsed {
        StoredBundleReceipt::V2(2, a, p, r, s, product) => {
            (a, p, r, s.entry, product.as_deref() == Some(id))
        }
        StoredBundleReceipt::V1(1, a, p, r, s) => (
            a,
            p,
            r,
            s.entry,
            !strict_v1 || (!s.info_sha256.is_empty() && s.info_sha256 == current.info_sha256),
        ),
        _ => return Ok(false),
    };
    Ok(product_matches
        && app_id == app.app_id
        && install_path == app.install_path
        && recorded_root == *root
        && recorded_entry == current.entry)
}

/// Whether the registered bundle is still the product `expected` was issued for.
#[cfg(target_os = "macos")]
pub(super) fn matches(app: &InstalledApp, expected: &str) -> AppResult<bool> {
    let (path, parent, id) = source(app, &update_roots(Some(app)))?;
    let snapshot = inspect(&parent, bundle_name(path)?, id.dev)?;
    same_bundle(expected, app, &id, &snapshot, true)
}

fn prove_in(app: &InstalledApp, roots: &[PathBuf]) -> AppResult<String> {
    let (path, parent, id) = source(app, roots)?;
    let snapshot = inspect(&parent, bundle_name(path)?, id.dev)?;
    receipt(app, &id, &snapshot)
}

fn isolate_in(
    app: &InstalledApp,
    expected: &str,
    dest: &Path,
    roots: &[PathBuf],
    strict_v1: bool,
) -> AppResult<()> {
    let (src, parent, parent_id) = source(app, roots)?;
    let name = bundle_name(src)?;
    let dest_name = bundle_name(dest)?;
    let recovery = walk(dest.parent().ok_or("缺少应用程序包恢复目录")?)?;
    let recovery_id = trusted_dir(&recovery, true)?;
    if parent_id.dev != recovery_id.dev || dest.starts_with(src) || dest == src {
        return Err("应用程序包恢复目录不在同卷独立位置，未移动".into());
    }
    let snapshot = inspect(&parent, name, parent_id.dev)?;
    if !same_bundle(expected, app, &parent_id, &snapshot, strict_v1)? {
        return Err("原应用程序包与安装凭据不符，未移动".into());
    }
    // Rename the entry in the held directory, not a reconstructed absolute
    // path. Both the move and a possible rollback refuse replacement.
    renameat_with(&parent, name, &recovery, dest_name, RenameFlags::NOREPLACE)
        .map_err(read_error)?;
    let verify = (|| -> AppResult<()> {
        if inspect(&recovery, dest_name, recovery_id.dev)? != snapshot {
            return Err("移入恢复目录的应用程序包身份不符".into());
        }
        if statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).err() != Some(Errno::NOENT) {
            return Err("原位置出现其他对象或无法核实".into());
        }
        parent.sync_all()?;
        recovery.sync_all()?;
        Ok(())
    })();
    if let Err(e) = verify {
        if let Err(rollback) =
            renameat_with(&recovery, dest_name, &parent, name, RenameFlags::NOREPLACE)
        {
            return Err(format!(
                "{e}；未覆盖原位置，恢复材料保留在 {}：{rollback}",
                dest.display()
            )
            .into());
        }
        return Err(e);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Signer {
    Unsigned,
    AdHoc,
    Team(String),
}

fn verify_publisher_continuity(prior: &Signer, next: &Signer) -> AppResult<()> {
    match (prior, next) {
        (Signer::Team(a), Signer::Team(b)) if a == b => Ok(()),
        (Signer::Unsigned, _) | (Signer::AdHoc, Signer::AdHoc | Signer::Team(_)) => Ok(()),
        _ => Err("新旧应用的签名发布者不同或签名已丢失，未替换原件".into()),
    }
}

// Read-only system observation. For an Apple-issued signing identity, both the
// declared identifier and the signing team must satisfy an OS-verified requirement.
#[cfg(target_os = "macos")]
fn observe_signer(path: &Path, id: &str) -> AppResult<Signer> {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    fn inspect(path: &Path, args: &[&str]) -> AppResult<(bool, String)> {
        use std::io::{Seek, SeekFrom};
        let mut log = tempfile::tempfile()?;
        let mut child = Command::new("/usr/bin/codesign")
            .env_clear()
            .env("LC_ALL", "C")
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log.try_clone()?)
            .spawn()?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > Duration::from_secs(25) || log.metadata()?.len() > 262144 {
                let _ = child.kill();
                let _ = child.wait();
                return Err("原生代码签名检查超时或输出过大，未替换".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        log.seek(SeekFrom::Start(0))?;
        let mut text = String::new();
        log.take(262145).read_to_string(&mut text)?;
        if text.len() > 262144 {
            return Err("原生签名信息超出上限".into());
        }
        Ok((status.success(), text))
    }
    let (signed, report) = inspect(path, &["--display", "--verbose=4"])?;
    if !signed {
        return if report
            .trim_end()
            .ends_with(": code object is not signed at all")
        {
            Ok(Signer::Unsigned)
        } else {
            Err("不能读取应用的原生签名标识".into())
        };
    }
    if report.lines().any(|l| l == "Signature=adhoc") {
        return if inspect(path, &["--verify", "--strict", "--all-architectures"])?.0 {
            Ok(Signer::AdHoc)
        } else {
            Err("临时签名校验失败".into())
        };
    }
    let team = report
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .filter(|v| {
            v.len() == 10
                && v.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
        .ok_or("无法核实发布者团队，请手动核对")?;
    let requirement=format!("=anchor apple generic and certificate leaf[subject.OU] = \"{team}\" and identifier \"{id}\"");
    if !inspect(
        path,
        &[
            "--verify",
            "--strict",
            "--all-architectures",
            "-R",
            &requirement,
        ],
    )?
    .0
    {
        return Err("签名无效或签名身份与描述不符".into());
    }
    Ok(Signer::Team(team.into()))
}

/// Only a trusted app root with a verifiable new bundle returns ownership proof.
pub(super) fn publish(
    staged: &Path,
    dest: &Path,
    upgrade: Option<(&InstalledApp, &str)>,
    app_id: &str,
    journal: &super::review::Previous,
) -> AppResult<(Option<PathBuf>, Option<String>)> {
    publish_in(
        staged,
        dest,
        upgrade,
        app_id,
        &update_roots(upgrade.map(|(app, _)| app)),
        journal,
        || Ok(()),
    )
}

#[cfg(test)]
pub(super) fn publish_in_fixture(
    staged: &Path,
    dest: &Path,
    upgrade: Option<(&InstalledApp, &str)>,
    app_id: &str,
    root: &Path,
    journal: &super::review::Previous,
) -> AppResult<(Option<PathBuf>, Option<String>)> {
    publish_in(
        staged,
        dest,
        upgrade,
        app_id,
        &[root.to_owned()],
        journal,
        || Ok(()),
    )
}

fn publish_in(
    staged: &Path,
    dest: &Path,
    upgrade: Option<(&InstalledApp, &str)>,
    app_id: &str,
    roots: &[PathBuf],
    journal: &super::review::Previous,
    before_commit: impl FnOnce() -> AppResult<()>,
) -> AppResult<(Option<PathBuf>, Option<String>)> {
    publish_with_hooks(
        staged,
        dest,
        upgrade,
        app_id,
        roots,
        journal,
        PublishHooks {
            #[cfg(target_os = "macos")]
            observe_signer: Some(&observe_signer),
            #[cfg(not(target_os = "macos"))]
            observe_signer: None,
            before_commit,
        },
    )
}

type SignerObserver<'a> = dyn Fn(&Path, &str) -> AppResult<Signer> + 'a;

struct PublishHooks<'a, F> {
    observe_signer: Option<&'a SignerObserver<'a>>,
    before_commit: F,
}

fn publish_with_hooks(
    staged: &Path,
    dest: &Path,
    upgrade: Option<(&InstalledApp, &str)>,
    app_id: &str,
    roots: &[PathBuf],
    journal: &super::review::Previous,
    hooks: PublishHooks<'_, impl FnOnce() -> AppResult<()>>,
) -> AppResult<(Option<PathBuf>, Option<String>)> {
    let staged_name = bundle_name(staged)?;
    let dest_name = bundle_name(dest)?;
    let root_path = dest.parent().ok_or("缺少应用程序安装根")?;
    let stage_path = staged.parent().ok_or("缺少应用程序暂存目录")?;
    if stage_path.parent() != Some(root_path)
        || super::plan::detect_external_pm(dest, None).is_some()
    {
        return Err("应用程序暂存目录与安装位置不匹配".into());
    }
    super::single_file::checked_dir(root_path)?;
    let root = walk(root_path)?;
    let root_id = trusted_dir(&root, false)?;
    let name = stage_path.file_name().ok_or("缺少应用程序暂存目录名")?;
    let stage = File::from(openat(&root, name, DIR, Mode::empty()).map_err(read_error)?);
    let stage_id = trusted_dir(&stage, true)?;
    let pending = File::from(openat(&stage, staged_name, DIR, Mode::empty()).map_err(read_error)?);
    let pending_id = trusted_dir(&pending, false)?;
    if root_id.dev != stage_id.dev || root_id.dev != pending_id.dev {
        return Err("不支持跨卷应用程序安装".into());
    }
    let new_snapshot = if roots.iter().any(|r| r == root_path) {
        match inspect(&stage, staged_name, stage_id.dev) {
            Ok(snapshot) if snapshot.bundle == pending_id => Some(snapshot),
            Ok(_) => return Err("暂存应用程序包已变化".into()),
            Err(error) if upgrade.is_some() => return Err(error),
            Err(_) => None, // Unattested first install: never grant removal rights.
        }
    } else {
        None
    };
    let new_proof = new_snapshot
        .as_ref()
        .map(|snapshot| {
            let path = dest.to_str().ok_or("应用程序安装位置不能用于凭据")?;
            receipt_for(app_id, path, &root_id, snapshot)
        })
        .transpose()?;
    let recovery = if let Some((app, expected)) = upgrade {
        if new_proof.is_none()
            || app.app_id != app_id
            || Path::new(&app.install_path).as_os_str() != dest.as_os_str()
            || expected.is_empty()
        {
            return Err("无法核实新旧应用程序包与升级目标的身份".into());
        }
        let (src, src_parent, src_id) = source(app, roots)?;
        let prior = inspect(&src_parent, bundle_name(src)?, src_id.dev)?;
        if src_id != root_id || !same_bundle(expected, app, &src_id, &prior, false)? {
            return Err("原应用程序包与升级凭据不符，未替换".into());
        }
        let incoming = new_snapshot.as_ref().ok_or("新版应用程序包无法核实")?;
        let id = valid_identifier(prior.product.as_deref())
            .ok_or("旧应用缺少可核实的 Bundle Identifier，请手动核对")?;
        if incoming.product.as_deref() != Some(id) || prior.entry != incoming.entry {
            return Err("新旧应用的 Bundle Identifier 或主程序不同，未替换原件".into());
        }
        if let Some(observe) = hooks.observe_signer {
            let old = observe(src, id)?;
            let new = observe(staged, id)?;
            verify_publisher_continuity(&old, &new)?;
        }
        let dir = crate::installer::protected::private_builder()
            .prefix(".yezi-bundle-recovery-")
            .tempdir_in(root_path)?
            .keep();
        let backup = dir.join("previous.app");
        let recovery = walk(&dir)?;
        trusted_dir(&recovery, true)?;
        journal.prepare_switch(
            super::publication::Object::Bundle,
            dest,
            staged,
            Some(&backup),
            dest,
        )?;
        // Rechecks the receipt at the actual source mutation and verifies the
        // object after the move. Do not attach a recursive cleanup guard.
        if let Err(error) = isolate_in(app, expected, &backup, roots, false) {
            let _ = std::fs::remove_dir(&dir); // only succeeds if still empty
            return Err(error);
        }
        Some((recovery, backup, prior.bundle))
    } else {
        journal.prepare_switch(super::publication::Object::Bundle, dest, staged, None, dest)?;
        None
    };

    let recover = |reason: crate::AppError| -> AppResult<(Option<PathBuf>, Option<String>)> {
        if journal.publication.is_some() {
            return Err(reason);
        }
        if let Some((recovery, backup, prior)) = &recovery {
            let leaf = bundle_name(backup)?;
            if !same_dir(recovery, leaf, prior).unwrap_or(false) {
                return Err(format!("{reason}；旧版本隔离状态待核对：{}", backup.display()).into());
            }
            match renameat_with(recovery, leaf, &root, dest_name, RenameFlags::NOREPLACE) {
                Ok(()) => {
                    let _ = recovery.sync_all();
                    let _ = root.sync_all();
                    if let Some(parent) = backup.parent() {
                        let _ = std::fs::remove_dir(parent); // never recursive
                    }
                }
                Err(error) => {
                    return Err(format!(
                        "{reason}；未覆盖目标，原版本保留在 {}：{error}",
                        backup.display()
                    )
                    .into());
                }
            }
        }
        Err(reason)
    };
    let install = (|| -> AppResult<()> {
        (hooks.before_commit)()?;
        if Object::opened(&walk(root_path)?)? != root_id
            || !same_dir(&root, name, &stage_id)?
            || !same_dir(&stage, staged_name, &pending_id)?
        {
            return Err("暂存或目标目录已变化，未替换".into());
        }
        renameat_with(
            &stage,
            staged_name,
            &root,
            dest_name,
            RenameFlags::NOREPLACE,
        )
        .map_err(read_error)
    })();
    if let Err(error) = install {
        return recover(error);
    }

    let verify = (|| -> AppResult<()> {
        if !same_dir(&root, dest_name, &pending_id)? {
            return Err("安装后的应用程序包身份待核对".into());
        }
        if let Some(snapshot) = new_snapshot {
            if inspect(&root, dest_name, root_id.dev)? != snapshot {
                return Err("安装后的应用程序包内容待核对".into());
            }
        }
        root.sync_all()?;
        stage.sync_all()?;
        Ok(())
    })();
    if let Err(error) = verify {
        if journal.publication.is_some() {
            return Err(error);
        }
        // Do not move an unrelated replacement out of the target. If the
        // staged object survived unchanged, roll it back before restoring old.
        if same_dir(&root, dest_name, &pending_id).unwrap_or(false)
            && renameat_with(
                &root,
                dest_name,
                &stage,
                staged_name,
                RenameFlags::NOREPLACE,
            )
            .is_ok()
        {
            let _ = stage.sync_all();
            let _ = root.sync_all();
            return recover(error);
        }
        return match &recovery {
            Some((_, backup, _)) => {
                Err(format!("{error}；原版本保留在 {}", backup.display()).into())
            }
            None => Err(error),
        };
    }
    Ok((recovery.map(|(_, backup, _)| backup), new_proof))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
    };
    use tempfile::TempDir;

    struct Fixture {
        _temp: TempDir,
        app: InstalledApp,
        root: PathBuf,
        backup: PathBuf,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("Applications");
        let path = root.join("Fixture.app");
        fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
        fs::write(
            path.join("Contents/Info.plist"),
            "<plist><dict><key>CFBundleIdentifier</key><string>org.example.fixture</string><key>CFBundleExecutable</key><string>Fixture</string></dict></plist>",
        )
        .unwrap();
        fs::set_permissions(
            path.join("Contents/Info.plist"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let main = path.join("Contents/MacOS/Fixture");
        fs::write(&main, b"never run fixture").unwrap();
        fs::set_permissions(main, fs::Permissions::from_mode(0o700)).unwrap();
        let dest = base.join("recovery");
        fs::create_dir(&dest).unwrap();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
        let app = serde_json::from_value(serde_json::json!({
            "app_id":"fixture/example","app_name":"Fixture","install_path":path,
            "version":"1","installed_at":42,"install_method":"dmg","install_scope":"macos_app",
            "asset_name":"","asset_sha256":""
        }))
        .unwrap();
        Fixture {
            _temp: temp,
            app,
            root,
            backup: dest.join("Previous.app"),
        }
    }

    #[test]
    fn valid_binary_plist_can_identify_the_same_bound_bundle() {
        let mut f = fixture();
        let root = f.root.clone();
        let path = Path::new(&f.app.install_path);
        let bytes=hex::decode("62706c6973743030d101025f1012434642756e646c6545786563757461626c655746697874757265080b200000000000000101000000000000000300000000000000000000000000000028").unwrap();
        fs::write(path.join("Contents/Info.plist"), bytes).unwrap();
        assert!(prove_in(&f.app, std::slice::from_ref(&root)).is_ok());
        f.app.install_scope = Some(yezi_model::models::InstallScope::ExternalInplace);
        assert_eq!(user_update_root(&f.app, &root), Some(root));
    }

    #[test]
    fn writable_plist_cannot_authorize_a_bundle_move() {
        let f = fixture();
        let plist = Path::new(&f.app.install_path).join("Contents/Info.plist");
        assert_eq!(
            fs::metadata(&plist).unwrap().permissions().mode() & 0o777,
            0o644
        );
        assert!(prove_in(&f.app, std::slice::from_ref(&f.root)).is_ok());
        fs::set_permissions(&plist, fs::Permissions::from_mode(0o664)).unwrap();
        assert!(prove_in(&f.app, &[f.root]).is_err());
        assert_eq!(
            fs::metadata(&plist).unwrap().permissions().mode() & 0o777,
            0o664
        );
    }

    #[test]
    fn isolate_moves_exact_bundle_without_touching_neighbor_or_deleting_contents() {
        let fixture = fixture();
        let roots = [fixture.root.clone()];
        let neighbor = fixture.root.join("Keep.app");
        fs::create_dir(&neighbor).unwrap();
        let proof = prove_in(&fixture.app, &roots).unwrap();
        isolate_in(&fixture.app, &proof, &fixture.backup, &roots, true).unwrap();
        assert!(neighbor.is_dir());
        assert!(!Path::new(&fixture.app.install_path).exists());
        assert_eq!(
            fs::read(fixture.backup.join("Contents/MacOS/Fixture")).unwrap(),
            b"never run fixture"
        );
    }

    #[test]
    fn changed_object_or_existing_destination_is_never_replaced() {
        let fixture = fixture();
        let roots = [fixture.root.clone()];
        let proof = prove_in(&fixture.app, &roots).unwrap();
        fs::create_dir(&fixture.backup).unwrap();
        assert!(isolate_in(&fixture.app, &proof, &fixture.backup, &roots, true).is_err());
        assert!(fixture.backup.is_dir());
        fs::remove_dir(&fixture.backup).unwrap();

        let main = Path::new(&fixture.app.install_path).join("Contents/MacOS/Fixture");
        other_product(&fixture.app);
        assert!(isolate_in(&fixture.app, &proof, &fixture.backup, &roots, true).is_err());
        assert!(main.exists());
        assert!(!fixture.backup.exists());
    }

    /// Rewrites the installed bundle's identifier, as when another product
    /// with the same name now sits at the registered path.
    fn other_product(app: &InstalledApp) {
        let plist = Path::new(&app.install_path).join("Contents/Info.plist");
        let xml = fs::read_to_string(&plist).unwrap();
        fs::remove_file(&plist).unwrap();
        fs::write(
            &plist,
            xml.replace("org.example.fixture", "org.example.viewer"),
        )
        .unwrap();
        fs::set_permissions(&plist, fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_self_updated_bundle_with_the_same_identifier_is_still_the_installed_app() {
        let fixture = fixture();
        let roots = [fixture.root.clone()];
        let proof = prove_in(&fixture.app, &roots).unwrap();
        // A self-updater replaces the program with a new file.
        let main = Path::new(&fixture.app.install_path).join("Contents/MacOS/Fixture");
        fs::remove_file(&main).unwrap();
        fs::write(&main, b"self-updated fixture").unwrap();
        fs::set_permissions(&main, fs::Permissions::from_mode(0o700)).unwrap();
        assert_ne!(prove_in(&fixture.app, &roots).unwrap(), proof);
        isolate_in(&fixture.app, &proof, &fixture.backup, &roots, true).unwrap();
        assert_eq!(
            fs::read(fixture.backup.join("Contents/MacOS/Fixture")).unwrap(),
            b"self-updated fixture"
        );
    }

    fn new_stage(root: &Path) -> PathBuf {
        let dir = crate::installer::protected::private_builder()
            .prefix(".yezi-stage-")
            .tempdir_in(root)
            .unwrap()
            .keep();
        let bundle = dir.join("Fixture.app");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::write(
            bundle.join("Contents/Info.plist"),
            "<plist><dict><key>CFBundleIdentifier</key><string>org.example.fixture</string><key>CFBundleExecutable</key><string>Fixture</string></dict></plist>",
        )
        .unwrap();
        fs::set_permissions(
            bundle.join("Contents/Info.plist"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let main = bundle.join("Contents/MacOS/Fixture");
        fs::write(&main, b"inert new object").unwrap();
        fs::set_permissions(main, fs::Permissions::from_mode(0o700)).unwrap();
        bundle
    }

    #[test]
    fn publish_rejects_replaced_bundle_before_moving_it() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let dest = Path::new(&fx.app.install_path);
        let current_file = dest.join("Contents/MacOS/Fixture");
        let old = prove_in(&fx.app, &roots).unwrap();
        let stage = new_stage(&fx.root);
        fs::write(&current_file, b"unrelated replacement").unwrap();
        other_product(&fx.app);
        assert!(publish_in(
            &stage,
            dest,
            Some((&fx.app, &old)),
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || Ok(())
        )
        .is_err());
        assert_eq!(fs::read(current_file).unwrap(), b"unrelated replacement");
        assert!(stage.is_dir());
    }

    #[test]
    fn a_different_product_is_not_an_update_of_the_installed_app() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let old = prove_in(&fx.app, &roots).unwrap();
        let stage = new_stage(&fx.root);
        let path = stage.join("Contents/Info.plist");
        let xml = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            xml.replace("org.example.fixture", "org.example.viewer"),
        )
        .unwrap();
        let dest = Path::new(&fx.app.install_path);
        let err = publish_in(
            &stage,
            dest,
            Some((&fx.app, &old)),
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("Bundle Identifier"), "{err}");
        assert_eq!(prove_in(&fx.app, &roots).unwrap(), old);
        assert_eq!(
            fs::read(dest.join("Contents/MacOS/Fixture")).unwrap(),
            b"never run fixture"
        );
    }
    #[test]
    fn publish_upgrade_preserves_original_bundle_and_returns_new_receipt() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let old = prove_in(&fx.app, &roots).unwrap();
        let stage = new_stage(&fx.root);
        let dest = Path::new(&fx.app.install_path);
        let (backup, proof) = publish_in(
            &stage,
            dest,
            Some((&fx.app, &old)),
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || Ok(()),
        )
        .unwrap();
        let binary = "Contents/MacOS/Fixture";
        assert_eq!(fs::read(dest.join(binary)).unwrap(), b"inert new object");
        assert_eq!(
            fs::read(backup.unwrap().join(binary)).unwrap(),
            b"never run fixture"
        );
        assert_eq!(proof.unwrap(), prove_in(&fx.app, &roots).unwrap());
    }

    #[test]
    fn staged_bundle_publisher_observations_preserve_original_and_ledger_on_refusal() {
        use crate::installer::{managed, review, InstallerHost, TestInstallerHost};
        use std::cell::Cell;
        let team = || Signer::Team("FIXTURE001".into());
        let other = || Signer::Team("FIXTURE002".into());
        let cases = [
            ("same-verified-team", Some(team()), Some(team()), None, 2),
            (
                "unsigned",
                Some(Signer::Unsigned),
                Some(Signer::Unsigned),
                None,
                2,
            ),
            ("ad-hoc", Some(Signer::AdHoc), Some(Signer::AdHoc), None, 2),
            (
                "different-team",
                Some(team()),
                Some(other()),
                Some("签名发布者不同"),
                2,
            ),
            (
                "lost-signature",
                Some(team()),
                Some(Signer::Unsigned),
                Some("签名已丢失"),
                2,
            ),
            ("invalid-old", None, Some(team()), Some("签名无效"), 1),
            ("invalid-new", Some(team()), None, Some("签名无效"), 2),
            ("stale", Some(team()), Some(team()), Some("升级凭据不符"), 0),
            (
                "wrong-product",
                Some(team()),
                Some(team()),
                Some("Bundle Identifier"),
                0,
            ),
        ];
        for (case, old_signer, new_signer, denial, expected_observations) in cases {
            let mut f = fixture();
            let dest = f.root.join("我的 编辑器.app");
            std::fs::rename(&f.app.install_path, &dest).unwrap();
            f.app.install_path = dest.to_str().unwrap().to_owned();
            let neighbor = f.root.join("用户配置.txt");
            fs::write(&neighbor, b"leave neighbor").unwrap();
            let roots = [f.root.clone()];
            let proof = prove_in(&f.app, &roots).unwrap();
            let stage = new_stage(&f.root);
            let entry = "Contents/MacOS/Fixture";
            if case == "stale" {
                fs::write(dest.join(entry), b"new local bytes after preview").unwrap();
                other_product(&f.app);
            } else if case == "wrong-product" {
                let info = stage.join("Contents/Info.plist");
                let xml = fs::read_to_string(&info).unwrap();
                fs::write(
                    info,
                    xml.replace("org.example.fixture", "org.example.different"),
                )
                .unwrap();
            }
            let old_bytes = fs::read(dest.join(entry)).unwrap();
            let stage_bytes = fs::read(stage.join(entry)).unwrap();
            let db_path = f._temp.path().join("publisher.sqlite");
            let host = TestInstallerHost::new(yezi_db::Database::open(&db_path).unwrap());
            managed::record_installed(&host.db().unwrap(), &f.app).unwrap();
            let before = host.db().unwrap().installation(&f.app.app_id).unwrap();
            let journal = review::Previous::new(&host, Some(&f.app)).unwrap();
            let observed = Cell::new(0);
            let observe = |path: &Path, id: &str| {
                assert_eq!(id, "org.example.fixture");
                let step = observed.get();
                observed.set(step + 1);
                let signer = match step {
                    0 => {
                        assert_eq!(path, dest);
                        &old_signer
                    }
                    1 => {
                        assert_eq!(path, stage);
                        &new_signer
                    }
                    _ => panic!("unexpected OS observation"),
                };
                signer
                    .clone()
                    .ok_or_else(|| "签名无效或签名身份与描述不符".into())
            };
            let result = publish_with_hooks(
                &stage,
                &dest,
                Some((&f.app, &proof)),
                &f.app.app_id,
                &roots,
                &journal,
                PublishHooks {
                    observe_signer: Some(&observe),
                    before_commit: || Ok(()),
                },
            );
            assert_eq!(observed.get(), expected_observations, "{case}");
            drop(journal);
            drop(host);
            let db = yezi_db::Database::open(&db_path).unwrap();
            assert_eq!(fs::read(&neighbor).unwrap(), b"leave neighbor");
            let history = db.installation_history_page(0, 10).unwrap();
            if let Some(reason) = denial {
                let error = result.unwrap_err().to_string();
                assert!(error.contains(reason), "{case}: {error}");
                assert_eq!(fs::read(dest.join(entry)).unwrap(), old_bytes);
                assert_eq!(fs::read(stage.join(entry)).unwrap(), stage_bytes);
                assert_eq!(db.installation(&f.app.app_id).unwrap(), before);
                let row = db.get_installed_app(&f.app.app_id).unwrap().unwrap();
                assert_eq!(row.version, f.app.version);
                assert_eq!(row.install_path, f.app.install_path);
                assert!(history.is_empty(), "{case} opened a replacement journal");
            } else {
                let (backup, receipt) = result.unwrap();
                assert_eq!(fs::read(dest.join(entry)).unwrap(), stage_bytes);
                assert_eq!(fs::read(backup.unwrap().join(entry)).unwrap(), old_bytes);
                assert_eq!(receipt.unwrap(), prove_in(&f.app, &roots).unwrap());
                assert_eq!(history.len(), 1, "{case} keeps its old copy in recovery");
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn external_mac_bundle_public_binding_download_and_two_reopened_updates() {
        use crate::installer::{
            actions::{self, LifecycleAction},
            engine::InstallEngine,
            managed, tools, InstallMode, InstallRequest, InstallerHost, TestInstallerHost,
        };
        use std::io::Write as _;
        use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
        use yezi_model::models::InstallScope;
        use yezi_net::test_support::{serve, Reply};

        // Current picker sends the declared main path; root-only imports from
        // peers enter the exact same preview, apply and update operations.
        for use_main_path in [true, false] {
            let mut f = fixture();
            let root = &f.root;
            let home = root.parent().unwrap();
            let downloads = home.join("downloads");
            fs::create_dir(&downloads).unwrap();
            let renamed = root.join("My Editor.app");
            fs::rename(&f.app.install_path, &renamed).unwrap();
            if use_main_path {
                fs::write(
                    renamed.join("Contents/Info.plist"),
                    include_bytes!("../../tests/fixtures/048_external_editor_info.plist"),
                )
                .unwrap();
            }
            let entry = renamed.join("Contents/MacOS/Fixture");
            let wrong = root.join("Fixture.app");
            fs::create_dir_all(wrong.join("Contents")).unwrap();
            fs::write(
                wrong.join("Contents/placeholder"),
                b"same upstream name, different application",
            )
            .unwrap();
            let aux = renamed.join("Contents/MacOS/NotTheMain");
            fs::write(&aux, b"not the declared main").unwrap();

            let selected = if use_main_path { &entry } else { &renamed };
            let db_path = home.join("runtime.sqlite");
            let open = || {
                let mut host = TestInstallerHost::new(yezi_db::Database::open(&db_path).unwrap());
                host.data_dir = Some(home.to_owned());
                host.bundle_root = Some(root.to_owned());
                host.db()
                    .unwrap()
                    .set_setting("download_dir", downloads.to_str().unwrap())
                    .unwrap();
                host
            };
            let host = open();
            f.app.install_method = "system_import".into();
            f.app.install_scope = Some(InstallScope::ExternalInplace);
            f.app.install_path = aux.to_string_lossy().into_owned();
            managed::record_installed(&host.db().unwrap(), &f.app).unwrap();
            assert!(tools::preview_file_consent(
                &host,
                f.app.app_id.clone(),
                LifecycleAction::BindFile
            )
            .is_err());
            let assert_unbound = |host: &TestInstallerHost| {
                let db = host.db().unwrap();
                let installation = db.installation(&f.app.app_id).unwrap();
                assert!(installation.file_proof.is_none() && installation.removal_grant.is_none());
            };
            assert_unbound(&host);
            let mut app = f.app.clone();
            app.install_path = selected.to_string_lossy().into_owned();
            managed::record_installed(&host.db().unwrap(), &app).unwrap();

            fs::set_permissions(root, fs::Permissions::from_mode(0o500)).unwrap();
            let Err(read_only) =
                tools::preview_file_consent(&host, app.app_id.clone(), LifecycleAction::BindFile)
            else {
                panic!("read-only parent accepted the binding");
            };
            assert!(
                read_only.to_string().contains("父目录不可写"),
                "{read_only}"
            );
            fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();

            let expired =
                tools::preview_file_consent(&host, app.app_id.clone(), LifecycleAction::BindFile)
                    .unwrap()
                    .unwrap();
            let stale =
                tools::preview_file_consent(&host, app.app_id.clone(), LifecycleAction::BindFile)
                    .unwrap()
                    .unwrap();
            assert!(actions::apply(&host, expired.token).await.is_err());
            fs::write(&entry, b"updated outside before confirmation").unwrap();
            assert!(actions::apply(&host, stale.token).await.is_err());
            assert_unbound(&host);
            assert_eq!(
                host.db()
                    .unwrap()
                    .get_installed_app(&app.app_id)
                    .unwrap()
                    .unwrap()
                    .install_path,
                selected.to_string_lossy()
            );

            let preview =
                tools::preview_file_consent(&host, app.app_id.clone(), LifecycleAction::BindFile)
                    .unwrap()
                    .unwrap();
            assert_eq!(Path::new(&preview.target), renamed);
            actions::apply(&host, preview.token).await.unwrap();
            {
                let db = host.db().unwrap();
                let bound = db.get_installed_app(&app.app_id).unwrap().unwrap();
                assert_eq!(Path::new(&bound.install_path), renamed);
                let instance = db.installation(&app.app_id).unwrap();
                assert_eq!(instance.layout, "bundle");
                assert!(instance.file_proof.is_some() && instance.removal_grant.is_none());
            }
            drop(host);

            for version in ["2.0.0", "3.0.0"] {
                let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
                let options = zip::write::SimpleFileOptions::default();
                writer
                    .start_file("Fixture.app/Contents/Info.plist", options)
                    .unwrap();
                let plist = format!("<plist><dict><key>CFBundleIdentifier</key><string>org.example.fixture</string><key>CFBundleExecutable</key><string>Fixture</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>");
                writer.write_all(plist.as_bytes()).unwrap();
                writer
                    .start_file(
                        "Fixture.app/Contents/MacOS/Fixture",
                        options.unix_permissions(0o755),
                    )
                    .unwrap();
                writer.write_all(version.as_bytes()).unwrap();
                writer
                    .start_file("Fixture.app/Contents/Resources/readme.txt", options)
                    .unwrap();
                writer.write_all(&vec![b'a'; 640 * 1024]).unwrap();
                let payload = writer.finish().unwrap().into_inner();
                let amount = payload.len();
                let sha = yezi_model::sha256_digest_hex(&payload);
                let server = serve(move |_| Reply::ok(payload.clone())).await;
                let detail = serde_json::from_value(serde_json::json!({
                    "id": app.app_id, "name": "Fixture", "owner": "fixture", "repo": "example", "icon": "",
                    "icon_bg": "", "description": "", "category": "", "category_name": "",
                    "license": "", "stars": 0, "forks": 0, "latest_version": version,
                    "is_verified": false, "platforms": ["macos"], "readme_markdown": "", "changelog": "",
                    "releases": [{
                        "name": format!("Fixture-{version}-macos-x86_64.app.zip"), "size_bytes": amount,
                        "os": "macos", "arch": "x86_64", "kind": "portable_zip",
                        "download_url": format!("{}/archive", server.base), "sha256": sha,
                    }]
                })).unwrap();
                let host = open();
                host.db()
                    .unwrap()
                    .save_app_detail(&app.app_id, &detail)
                    .unwrap();
                let installed = InstallEngine::install_or_update_with_env(
                    None,
                    &host,
                    InstallRequest {
                        app_id: app.app_id.clone(),
                        mode: InstallMode::Update,
                        ..Default::default()
                    },
                    TargetHost::new(DetectedOs::MacOS, DetectedArch::X86_64),
                )
                .await
                .unwrap();
                assert_eq!(Path::new(&installed.install_path), renamed);
                assert_eq!(installed.version, version);
                assert_eq!(installed.install_scope, Some(InstallScope::ExternalInplace));
                assert_eq!(fs::read(&entry).unwrap(), version.as_bytes());
                assert_eq!(
                    fs::read(wrong.join("Contents/placeholder")).unwrap(),
                    b"same upstream name, different application"
                );
                assert!(server
                    .requests()
                    .iter()
                    .any(|request| request.starts_with("GET /archive ")));
                drop(host);

                let reopened = open();
                let db = reopened.db().unwrap();
                let instance = db.installation(&app.app_id).unwrap();
                let proof = prove_for_installer(&reopened, &installed).unwrap();
                assert_eq!(instance.file_proof.as_deref(), Some(proof.as_str()));
                assert_eq!(instance.ownership, "external");
                assert!(instance.removal_grant.is_none());
                // Each update is recorded and leaves no recovery copy behind.
                assert!(db.uninstall_history().unwrap().iter().all(|row| {
                    let row: serde_json::Value = serde_json::from_str(row).unwrap();
                    row["action"] == "update" && row["backup"].is_null()
                }));
                assert!(fs::read_dir(root)
                    .unwrap()
                    .filter_map(Result::ok)
                    .all(|e| !e.file_name().to_string_lossy().starts_with(".yezi-")));
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn renamed_external_bundle_is_bound_for_two_updates_without_removal_rights() {
        use crate::installer::{managed, review::Previous, InstallerHost, TestInstallerHost};
        use yezi_db::Database;
        use yezi_model::models::InstallScope;

        let mut f = fixture();
        let home = f.root.parent().unwrap();
        let custom = home.join("User Apps");
        fs::create_dir(&custom).unwrap();
        let dest = custom.join("My Editor.app");
        fs::rename(&f.app.install_path, &dest).unwrap();
        f.app.install_path = dest.to_string_lossy().into_owned();
        f.app.install_method = "system_import".into();
        f.app.install_scope = Some(InstallScope::ExternalInplace);
        let neighbor = f.root.join("My Editor.app");
        fs::create_dir_all(&neighbor).unwrap();
        fs::write(neighbor.join("neighbor.txt"), b"not this installation").unwrap();

        let binary = "Contents/MacOS/Fixture";
        let brew = home.join("Caskroom/editor/Fixture.app");
        fs::create_dir_all(&brew).unwrap();
        let mut brew_app = f.app.clone();
        brew_app.install_path = brew.to_string_lossy().into_owned();
        assert!(user_update_root(&brew_app, home).is_none());
        assert!(prove_in(&brew_app, &[brew.parent().unwrap().to_path_buf()]).is_err());
        assert!(brew.is_dir());

        assert_eq!(user_update_root(&f.app, home), Some(custom.clone()));
        let entries_before = fs::read_dir(&custom).unwrap().count();
        fs::set_permissions(&custom, fs::Permissions::from_mode(0o500)).unwrap();
        let blocked = check_update_parent(&dest).unwrap_err();
        assert!(blocked.to_string().contains("父目录不可写"), "{blocked}");
        assert_eq!(fs::read_dir(&custom).unwrap().count(), entries_before);
        fs::set_permissions(&custom, fs::Permissions::from_mode(0o700)).unwrap();
        check_update_parent(&dest).unwrap();
        assert_eq!(fs::read_dir(&custom).unwrap().count(), entries_before);

        let roots = [custom.clone()];
        let ledger = home.join("ledger.sqlite");
        {
            let db = Database::open(ledger.clone()).unwrap();
            managed::record_installed(&db, &f.app).unwrap();
            let proof = prove_in(&f.app, &roots).unwrap();
            db.exec_write(
                "UPDATE installation_instances SET layout='bundle',ownership='external',file_proof=?1 WHERE app_id=?2",
                rusqlite::params![proof, f.app.app_id],
            ).unwrap();
        }
        for (previous, version, previous_bytes) in [
            ("1", "2", b"never run fixture".as_slice()),
            ("2", "3", b"2".as_slice()),
        ] {
            let host = TestInstallerHost::new(Database::open(ledger.clone()).unwrap());
            let (app, instance) = {
                let db = host.db().unwrap();
                (
                    db.get_managed_record(&f.app.app_id).unwrap().unwrap(),
                    db.installation(&f.app.app_id).unwrap(),
                )
            };
            assert_eq!(app.version, previous);
            assert!(instance.removal_grant.is_none());
            let journal = Previous::new(&host, Some(&app)).unwrap();
            let stage = new_stage(&custom);
            fs::write(stage.join(binary), version).unwrap();
            let (backup, new_proof) = publish_in(
                &stage,
                &dest,
                Some((&app, instance.file_proof.as_deref().unwrap())),
                &app.app_id,
                &roots,
                &journal,
                || Ok(()),
            )
            .unwrap();
            assert_eq!(fs::read(dest.join(binary)).unwrap(), version.as_bytes());
            let backup = backup.unwrap();
            assert_eq!(fs::read(backup.join(binary)).unwrap(), previous_bytes);
            let mut updated = app;
            updated.version = version.into();
            let db = host.db().unwrap();
            db.durable(|| {
                journal.finish(&db, &backup)?;
                managed::record_upgrade(&db, &updated)?;
                db.exec_write(
                    "UPDATE installation_instances SET layout='bundle',ownership='external',file_proof=?1 WHERE app_id=?2",
                    rusqlite::params![new_proof, updated.app_id],
                )?;
                Ok(())
            }).unwrap();
            let next = db.installation(&updated.app_id).unwrap();
            assert_eq!(
                next.file_proof.as_deref(),
                Some(prove_in(&updated, &roots).unwrap().as_str())
            );
            assert_eq!(next.ownership, "external");
            assert!(next.removal_grant.is_none());
            assert!(db
                .uninstall_history()
                .unwrap()
                .iter()
                .any(|row| row.contains("available")));
        }
        assert_eq!(
            fs::read(neighbor.join("neighbor.txt")).unwrap(),
            b"not this installation"
        );
        assert!(!custom.join("Fixture.app").exists());
    }

    #[test]
    fn fresh_bundle_publish_refuses_a_late_even_empty_target() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let stage = new_stage(&fx.root);
        let dest = fx.root.join("Other.app");
        let result = publish_in(
            &stage,
            &dest,
            None,
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || {
                fs::create_dir(&dest)?;
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dest).unwrap().count(), 0);
        assert!(stage.is_dir());
    }

    #[test]
    fn fresh_bundle_with_unreadable_plist_grants_no_removal_proof() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let stage = new_stage(&fx.root);
        fs::write(stage.join("Contents/Info.plist"), b"bplist00fixture").unwrap();
        let dest = fx.root.join("Other.app");
        let result = publish_in(
            &stage,
            &dest,
            None,
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(result, (None, None));
        assert!(dest.is_dir());
        // Also exercise the public adapter with a fresh user-selected root.
        let stage = new_stage(&fx.root);
        let outside = fx.root.join("Custom.app");
        assert_eq!(
            publish(
                &stage,
                &outside,
                None,
                &fx.app.app_id,
                &crate::installer::review::Previous::fixture()
            )
            .unwrap(),
            (None, None)
        );
    }

    #[test]
    fn late_upgrade_collision_keeps_the_prior_bundle_in_recovery() {
        let fx = fixture();
        let roots = [fx.root.clone()];
        let old = prove_in(&fx.app, &roots).unwrap();
        let stage = new_stage(&fx.root);
        let dest = Path::new(&fx.app.install_path);
        let result = publish_in(
            &stage,
            dest,
            Some((&fx.app, &old)),
            &fx.app.app_id,
            &roots,
            &crate::installer::review::Previous::fixture(),
            || {
                fs::create_dir(dest)?;
                fs::write(dest.join("new-arrival"), b"leave me alone")?;
                Ok(())
            },
        );
        assert!(result.unwrap_err().to_string().contains("原版本保留"));
        assert_eq!(
            fs::read(dest.join("new-arrival")).unwrap(),
            b"leave me alone"
        );
        let recovery = fs::read_dir(&fx.root)
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".yezi-bundle-recovery-")
            })
            .unwrap();
        assert_eq!(
            fs::read(recovery.path().join("previous.app/Contents/MacOS/Fixture")).unwrap(),
            b"never run fixture"
        );
    }

    #[test]
    fn package_executable_must_be_unambiguous_and_top_level() {
        let name = |s: &str| entry_from_meta(&yezi_scanner::macos::parse_info_plist(s.as_bytes())?);
        let key = "<key>CFBundleExecutable</key><string>Fixture</string>";
        assert_eq!(
            name(&format!(
                "<plist version=\"1.0\"><dict>{key}</dict></plist>"
            )),
            Some("Fixture".to_string())
        );
        assert!(name(&format!(
            "<plist><dict><key>Attributes</key><dict>{key}</dict></dict></plist>"
        ))
        .is_none());
        assert!(name(&format!("<plist><dict>{key}{key}</dict></plist>")).is_none());
        assert!(name(&format!("<plist><dict/><dict>{key}</dict></plist>")).is_none());
        assert!(name(
            "<plist><dict><key>CFBundleExecutable</key><string>../../other</string></dict></plist>"
        )
        .is_none());
    }

    #[test]
    fn symlinks_and_unapproved_roots_are_not_proof() {
        let fixture = fixture();
        let roots = [fixture.root.clone()];
        assert!(prove_in(&fixture.app, &[]).is_err());
        let path = Path::new(&fixture.app.install_path);
        let executable = path.join("Contents/MacOS/Fixture");
        let old = path.join("Contents/MacOS/Real");
        fs::rename(&executable, &old).unwrap();
        symlink(&old, &executable).unwrap();
        assert!(prove_in(&fixture.app, &roots).is_err());
        assert_eq!(executable.read_link().unwrap(), old);
    }
}
