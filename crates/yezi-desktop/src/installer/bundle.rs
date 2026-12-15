//! Identify and quarantine the exact application bundle. The registered path
//! and a bundle's name are not, by themselves, authority to move an object.
use crate::AppResult;
use rustix::{
    fs::{openat, renameat_with, statat, AtFlags, Mode, OFlags, RenameFlags, CWD},
    io::Errno,
};
use serde::Serialize;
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

#[cfg(target_os = "macos")]
pub(super) fn prove(app: &InstalledApp) -> AppResult<String> {
    prove_in(app, &allowed_roots())
}

#[cfg(target_os = "macos")]
pub(super) fn isolate(app: &InstalledApp, expected: &str, dest: &Path) -> AppResult<()> {
    isolate_in(app, expected, dest, &allowed_roots())
}

#[cfg(target_os = "macos")]
fn allowed_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = super::paths::user_home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

fn read_error(e: Errno) -> crate::AppError {
    io::Error::from(e).into()
}

#[derive(PartialEq, Eq, Serialize)]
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

// Read only an unambiguous, top-level CFBundleExecutable in an XML plist.
// No external entities or binary-plist fallback is used for authorizing a move.
fn executable_name(xml: &str) -> Option<&str> {
    use std::sync::OnceLock;
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| {
        regex::Regex::new(
            r"(?s)<!--.*?-->|<\?.*?\?>|<!DOCTYPE [^<>\[\]]*>|</?[a-zA-Z][^<>]*>|[^<]+",
        )
        .expect("fixed XML tokenizer")
    });
    let mut stack = Vec::new();
    let mut after = 0;
    let mut value = None;
    let mut document = false;
    let mut candidate = false;
    let mut expect_string = false;
    let mut scalar: Option<&str> = None;
    let mut principal_dict = false;
    for token in tokens.find_iter(xml) {
        if token.start() != after {
            return None;
        }
        after = token.end();
        let s = token.as_str();
        if s.starts_with("<!--") || s.starts_with("<?") || s.starts_with("<!DOCTYPE ") {
            continue;
        }
        if let Some(closing) = s.strip_prefix("</") {
            let tag = closing.strip_suffix('>')?.trim();
            if stack.pop()? != tag {
                return None;
            }
            if stack == ["plist", "dict"] {
                if tag == "key" && candidate {
                    expect_string = scalar.take()?.trim() == "CFBundleExecutable";
                    candidate = false;
                } else if tag == "string" && expect_string {
                    let name = scalar.take()?;
                    if name.trim() != name
                        || name.contains('&')
                        || name.starts_with('.')
                        || !super::single_file::safe_component(name)
                        || value.replace(name).is_some()
                    {
                        return None;
                    }
                    expect_string = false;
                }
            }
        } else if let Some(opening) = s.strip_prefix('<') {
            let content = opening.strip_suffix('>')?.trim();
            let tag = content
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()?;
            let top = stack == ["plist", "dict"];
            if (expect_string && !(top && content == "string")) || candidate {
                return None;
            }
            if stack.is_empty() {
                if document || tag != "plist" {
                    return None;
                }
                document = true;
            } else if stack == ["plist"] {
                if tag != "dict" || principal_dict {
                    return None;
                }
                principal_dict = true;
            }
            if top && tag == "key" && !content.ends_with('/') {
                candidate = true;
                scalar = None;
            }
            if !content.ends_with('/') {
                stack.push(tag);
            }
        } else if candidate || (expect_string && stack == ["plist", "dict", "string"]) {
            if scalar.replace(s).is_some() {
                return None;
            }
        } else if stack.is_empty() && !s.trim().is_empty() {
            return None;
        }
    }
    if stack.is_empty() && after == xml.len() && !expect_string {
        value
    } else {
        None
    }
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
    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let entry = executable_name(text).ok_or("应用程序包缺少可核实的主程序描述")?;
    let main = file(&macos, OsStr::new(entry))?;
    let main_id = Regular::read(&main, MAX_EXECUTABLE, true)?;
    let mut hash = Sha256::new();
    let n = io::copy(&mut (&main).take(main_id.bytes + 1), &mut hash)?;
    if n != main_id.bytes
        || Regular::read(&main, MAX_EXECUTABLE, true)? != main_id
        || Regular::read(&file(&macos, OsStr::new(entry))?, MAX_EXECUTABLE, true)? != main_id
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
        entry: entry.into(),
        info: info_id,
        executable: main_id,
        info_sha256: hex::encode(Sha256::digest(&bytes)),
        executable_sha256: hex::encode(hash.finalize()),
    })
}

fn receipt(app: &InstalledApp, root: &Object, snapshot: &Snapshot) -> AppResult<String> {
    Ok(serde_json::to_string(&(
        1,
        &app.app_id,
        &app.install_path,
        root,
        snapshot,
    ))?)
}

fn prove_in(app: &InstalledApp, roots: &[PathBuf]) -> AppResult<String> {
    let (path, parent, id) = source(app, roots)?;
    let snapshot = inspect(&parent, bundle_name(path)?, id.dev)?;
    receipt(app, &id, &snapshot)
}

fn isolate_in(app: &InstalledApp, expected: &str, dest: &Path, roots: &[PathBuf]) -> AppResult<()> {
    let (src, parent, parent_id) = source(app, roots)?;
    let name = bundle_name(src)?;
    let dest_name = bundle_name(dest)?;
    let recovery = walk(dest.parent().ok_or("缺少应用程序包恢复目录")?)?;
    let recovery_id = trusted_dir(&recovery, true)?;
    if parent_id.dev != recovery_id.dev || dest.starts_with(src) || dest == src {
        return Err("应用程序包恢复目录不在同卷独立位置，未移动".into());
    }
    let snapshot = inspect(&parent, name, parent_id.dev)?;
    if expected != receipt(app, &parent_id, &snapshot)? {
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
            "<plist><dict><key>CFBundleExecutable</key><string>Fixture</string></dict></plist>",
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
    fn isolate_moves_exact_bundle_without_touching_neighbor_or_deleting_contents() {
        let fixture = fixture();
        let roots = [fixture.root.clone()];
        let neighbor = fixture.root.join("Keep.app");
        fs::create_dir(&neighbor).unwrap();
        let proof = prove_in(&fixture.app, &roots).unwrap();
        isolate_in(&fixture.app, &proof, &fixture.backup, &roots).unwrap();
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
        assert!(isolate_in(&fixture.app, &proof, &fixture.backup, &roots).is_err());
        assert!(fixture.backup.is_dir());
        fs::remove_dir(&fixture.backup).unwrap();

        let main = Path::new(&fixture.app.install_path).join("Contents/MacOS/Fixture");
        let old = main.with_file_name("Old");
        fs::rename(&main, &old).unwrap();
        fs::copy(old, &main).unwrap();
        assert!(isolate_in(&fixture.app, &proof, &fixture.backup, &roots).is_err());
        assert!(main.exists());
        assert!(!fixture.backup.exists());
    }

    #[test]
    fn package_executable_must_be_unambiguous_and_top_level() {
        let key = "<key>CFBundleExecutable</key><string>Fixture</string>";
        assert_eq!(
            executable_name(&format!(
                "<plist version=\"1.0\"><dict>{key}</dict></plist>"
            )),
            Some("Fixture")
        );
        assert!(executable_name(&format!(
            "<plist><dict><key>Attributes</key><dict>{key}</dict></dict></plist>"
        ))
        .is_none());
        assert!(executable_name(&format!("<plist><dict>{key}{key}</dict></plist>")).is_none());
        assert!(executable_name(&format!("<plist><dict/><dict>{key}</dict></plist>")).is_none());
        assert!(executable_name(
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
