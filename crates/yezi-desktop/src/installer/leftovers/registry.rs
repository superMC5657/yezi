//! The only writable namespace is a direct HKCU\Software product key.
//! Both views must agree. Application restore writes raw typed values in a
//! transaction; the companion .reg is never run.
use super::{
    files,
    policy::{Budget, Node, LIMIT},
    root, History,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    ptr::null_mut,
};
use winreg::{enums::*, transaction::Transaction, RegKey, RegValue};

const VIEW: &str = "HKCU-software-shared-32-64";
const JSON_LIMIT: usize = LIMIT * 5;
const EXPORT_LIMIT: usize = LIMIT * 10;
const REG: &str = "001.reg";
const MANIFEST: &str = "manifest.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    view: String,
    scan_id: String,
    original_path: String,
    record: History,
    sha256: String,
    tree: Node,
}

fn invalid() -> io::Error {
    io::Error::other("注册表或备份不完整、已改变或身份不符")
}
fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn hash(tree: &Node) -> io::Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(tree)?).into())
}

// Use bounded wide buffers instead of fixed-size iterators which can
// truncate names. MORE_DATA, malformed UTF-16 and unknown types fail closed.
fn read(
    k: &RegKey,
    tx: &Transaction,
    view: u32,
    depth: usize,
    budget: &mut Budget,
) -> io::Result<Node> {
    use windows_sys::Win32::{
        Foundation::ERROR_NO_MORE_ITEMS,
        System::Registry::{RegEnumKeyExW, RegEnumValueW},
    };
    let mut values = vec![];
    let mut children = vec![];
    let mut wide = vec![0u16; 16384];
    let mut data = vec![0u8; LIMIT / 4];
    for index in 0.. {
        let mut n = wide.len() as u32;
        let mut size = data.len() as u32;
        let mut kind = 0;
        // SAFETY: key lives through the call and both output buffer capacities
        // are supplied in their respective API units.
        let status = unsafe {
            RegEnumValueW(
                k.raw_handle() as _,
                index,
                wide.as_mut_ptr(),
                &mut n,
                null_mut(),
                &mut kind,
                data.as_mut_ptr(),
                &mut size,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let label = String::from_utf16(&wide[..n as usize]).map_err(|_| invalid())?;
        budget.debit(&label, size as usize, depth)?;
        if kind == REG_LINK as u32 {
            return Err(invalid());
        }
        values.push((label, kind, data[..size as usize].to_vec()));
    }
    drop(data);
    for index in 0.. {
        let mut n = 256;
        // SAFETY: wide has space for a complete subkey name and terminator.
        let status = unsafe {
            RegEnumKeyExW(
                k.raw_handle() as _,
                index,
                wide.as_mut_ptr(),
                &mut n,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let name = String::from_utf16(&wide[..n as usize]).map_err(|_| invalid())?;
        budget.debit(&name, 0, depth + 1)?;
        if name.contains('\\') || name.is_empty() {
            return Err(invalid());
        }
        let child = k.open_subkey_transacted_with_options_flags(
            &name,
            tx,
            REG_OPTION_OPEN_LINK,
            KEY_READ | view,
        )?;
        children.push((name, read(&child, tx, view, depth + 1, budget)?));
    }
    values.sort();
    children.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Node { values, children })
}
fn snapshot(key: &str, tx: &Transaction) -> io::Result<Node> {
    if !key
        .strip_prefix(r"Software\")
        .is_some_and(super::valid_name)
    {
        return Err(invalid());
    }
    let get = |view| -> io::Result<Node> {
        let k = root(false).open_subkey_transacted_with_options_flags(
            key,
            tx,
            REG_OPTION_OPEN_LINK,
            KEY_READ | view,
        )?;
        let mut budget = Budget::default();
        budget.debit("", 0, 0)?;
        read(&k, tx, view, 0, &mut budget)
    };
    let tree = get(KEY_WOW64_64KEY)?;
    if tree != get(KEY_WOW64_32KEY)? {
        return Err(invalid());
    }
    tree.validate()?;
    Ok(tree)
}
pub(super) fn product(key: &str, exe: &Path) -> io::Result<([u8; 32], u64)> {
    let tree = snapshot(key, &Transaction::new()?)?;
    tree.product(exe.to_str().ok_or_else(invalid)?)?;
    let json = serde_json::to_vec(&tree)?;
    if json.len() > JSON_LIMIT {
        return Err(invalid());
    }
    Ok((hash(&tree)?, json.len() as u64))
}

fn require_absent(key: &str) -> io::Result<()> {
    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
        match root(false).open_subkey_with_options_flags(key, REG_OPTION_OPEN_LINK, KEY_READ | view)
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(io::Error::other("原键已存在或不可核实，禁止覆盖")),
        }
    }
    Ok(())
}

fn remove_tree(key: &str, tree: &Node, tx: &Transaction) -> io::Result<()> {
    let k = root(false).open_subkey_transacted_with_options_flags(
        key,
        tx,
        REG_OPTION_OPEN_LINK,
        KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
    )?;
    for (name, sub) in &tree.children {
        remove_tree(&format!(r"{key}\{name}"), sub, tx)?;
    }
    for (name, _, _) in &tree.values {
        k.delete_value(name)?;
    }
    let empty = read(&k, tx, KEY_WOW64_64KEY, 0, &mut Budget::default())?;
    if !empty.values.is_empty() || !empty.children.is_empty() {
        return Err(invalid());
    }
    drop(k);
    root(false).delete_subkey_transacted(key, tx)
}
fn write_tree(key: &str, node: &Node, tx: &Transaction) -> io::Result<()> {
    let (k, disposition) = root(false).create_subkey_transacted(key, tx)?;
    if disposition != REG_CREATED_NEW_KEY {
        return Err(io::Error::other("已有注册表键，拒绝覆盖"));
    }
    for (name, kind, bytes) in &node.values {
        let vtype = [
            REG_NONE,
            REG_SZ,
            REG_EXPAND_SZ,
            REG_BINARY,
            REG_DWORD,
            REG_DWORD_BIG_ENDIAN,
            REG_MULTI_SZ,
            REG_QWORD,
        ]
        .into_iter()
        .find(|t| t.clone() as u32 == *kind)
        .ok_or_else(invalid)?;
        k.set_raw_value(
            name,
            &RegValue {
                vtype,
                bytes: bytes.clone().into(),
            },
        )?;
    }
    for (name, sub) in &node.children {
        write_tree(&format!(r"{key}\{name}"), sub, tx)?;
    }
    Ok(())
}

struct Bundle {
    _parents: Vec<File>,
    _dir: File,
    reg: File,
    manifest: File,
}
fn read_limited(mut f: &File, limit: usize) -> io::Result<Vec<u8>> {
    let len = f.metadata()?.len();
    if len == 0 || len > limit as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    f.rewind()?;
    f.take(len + 1).read_to_end(&mut bytes)?;
    if bytes.len() != len as usize {
        return Err(invalid());
    }
    Ok(bytes)
}

impl Bundle {
    fn open(base: &Path, r: &History, create: bool) -> io::Result<Self> {
        if r.id.len() != 32 || !r.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let dir = base.join(&r.id);
        if dir.join(REG).to_str() != r.backup.as_deref() {
            return Err(invalid());
        }
        let parents = files::private_dir(base, create)?;
        if create {
            fs::create_dir(&dir)?;
        }
        let directory = files::open(&dir, true, 0, 3)?;
        files::private(&directory)?;
        let open = |name: &str| -> io::Result<File> {
            let path = dir.join(name);
            let f = if create {
                File::options()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .share_mode(0)
                    .custom_flags(files::FLAGS)
                    .open(&path)?
            } else {
                files::open(&path, false, 0, 0)?
            };
            files::verify(&f, &path, false)?;
            files::private(&f)?;
            Ok(f)
        };
        Ok(Self {
            _parents: parents,
            _dir: directory,
            reg: open(REG)?,
            manifest: open(MANIFEST)?,
        })
    }
    fn digest(&self, json: &[u8]) -> io::Result<String> {
        let ids = (
            files::identity(&self.manifest)?,
            files::identity(&self.reg)?,
        );
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(&ids)?);
        hasher.update(json);
        Ok(hex::encode(hasher.finalize()))
    }
    fn validate(&self, r: &History, scan_id: &str, exe: &Path) -> io::Result<Manifest> {
        let json = read_limited(&self.manifest, JSON_LIMIT)?;
        let reg = read_limited(&self.reg, EXPORT_LIMIT)?;
        if r.digest.as_deref() != Some(self.digest(&json)?.as_str())
            || r.size_bytes != Some((json.len() + reg.len()) as u64)
        {
            return Err(invalid());
        }
        let m: Manifest = serde_json::from_slice(&json)?;
        let key = r.target.strip_prefix("HKCU\\").ok_or_else(invalid)?;
        let path = exe.to_str().ok_or_else(invalid)?;
        if m.schema != 2
            || m.view != VIEW
            || m.scan_id != scan_id
            || m.original_path != path
            || m.record.id != r.id
            || m.record.version != r.version
            || m.record.installation_id != r.installation_id
            || m.record.app_id != r.app_id
            || m.record.name != r.name
            || m.record.created != r.created
            || m.record.target != r.target
            || m.record.backup != r.backup
            || m.sha256 != sha(&reg)
            || !super::valid_name(&r.name)
            || key != format!(r"Software\{}", r.name)
            || m.tree.export(key)? != reg
        {
            return Err(invalid());
        }
        m.tree.product(path)?;
        Ok(m)
    }
}

pub(super) fn clean(
    base: &Path,
    r: &mut History,
    key: &str,
    exe: &Path,
    expected: &[u8; 32],
    scan_id: &str,
    save: impl FnOnce(&History) -> io::Result<()>,
) -> io::Result<()> {
    let tx = Transaction::new()?;
    let tree = snapshot(key, &tx)?;
    if hash(&tree)? != *expected {
        return Err(invalid());
    }
    tree.product(exe.to_str().ok_or_else(invalid)?)?;
    let bytes = tree.export(key)?;
    r.status = "exported".into();
    r.backup = Some(
        base.join(&r.id)
            .join(REG)
            .to_str()
            .ok_or_else(invalid)?
            .to_owned(),
    );
    let manifest = Manifest {
        schema: 2,
        view: VIEW.into(),
        scan_id: scan_id.into(),
        original_path: exe.to_str().ok_or_else(invalid)?.into(),
        record: r.clone(),
        sha256: sha(&bytes),
        tree,
    };
    let json = serde_json::to_vec(&manifest)?;
    if json.len() > JSON_LIMIT || bytes.len() > EXPORT_LIMIT {
        return Err(invalid());
    }
    let mut bundle = Bundle::open(base, r, true)?;
    bundle.reg.write_all(&bytes)?;
    bundle.reg.sync_all()?;
    bundle.manifest.write_all(&json)?;
    bundle.manifest.sync_all()?;
    r.digest = Some(bundle.digest(&json)?);
    r.size_bytes = Some((json.len() + bytes.len()) as u64);
    bundle.validate(r, scan_id, exe)?;
    save(r)?;
    if snapshot(key, &tx)? != manifest.tree || snapshot(key, &Transaction::new()?)? != manifest.tree
    {
        return Err(invalid());
    }
    super::absent(exe)?;
    remove_tree(key, &manifest.tree, &tx)?;
    bundle.validate(r, scan_id, exe)?;
    tx.commit()
}

fn verify_material(base: &Path, r: &History, row: &History) -> io::Result<(Bundle, Manifest)> {
    let exe = Path::new(row.target.trim_matches('"'));
    let bundle = Bundle::open(base, r, false)?;
    let manifest = bundle.validate(r, &row.id, exe)?;
    let scan = super::scan_info(row).map_err(io::Error::other)?;
    if !scan.recovery_matches(&r.target, &hex::encode(hash(&manifest.tree)?)) {
        return Err(invalid());
    }
    Ok((bundle, manifest))
}

fn checked(
    base: &Path,
    r: &History,
    row: &History,
    delete: bool,
) -> io::Result<(Bundle, Manifest)> {
    if delete && r.status != "restored" {
        return Err(io::Error::other("原始注册表未核实恢复，必须保留备份"));
    }
    let (bundle, m) = verify_material(base, r, row)?;
    let key = r.target.strip_prefix("HKCU\\").ok_or_else(invalid)?;
    if delete {
        if snapshot(key, &Transaction::new()?)? != m.tree {
            return Err(io::Error::other("恢复后的注册表树已变化，必须保留备份"));
        }
        // The two files jointly constitute a backup. Ordinary handle-based
        // disposition, sequential renames or a shell operation can discard
        // only one member. No verified atomic pair-delete is available.
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "无法原子删除成对备份文件，已保留完整备份",
        ));
    }
    require_absent(key)?;
    Ok((bundle, m))
}

/// Resolve journal status from the verified complete tree, never by
/// replaying a write. Unknown or conflicting states stay pending.
pub(super) fn reconciled_status(
    base: &Path,
    r: &History,
    row: &History,
) -> io::Result<Option<&'static str>> {
    let (_bundle, manifest) = verify_material(base, r, row)?;
    let key = r.target.strip_prefix("HKCU\\").ok_or_else(invalid)?;
    match r.status.as_str() {
        "exported" => Ok(require_absent(key).is_ok().then_some("removed")),
        "restoring" => Ok(snapshot(key, &Transaction::new()?)
            .is_ok_and(|tree| tree == manifest.tree)
            .then_some("restored")),
        _ => Ok(None),
    }
}

pub(super) fn check(base: &Path, r: &History, row: &History, delete: bool) -> io::Result<()> {
    checked(base, r, row, delete).map(drop)
}

pub(super) fn apply(base: &Path, r: &History, row: &History, delete: bool) -> io::Result<()> {
    let (_bundle, manifest) = checked(base, r, row, delete)?;
    let key = r.target.strip_prefix("HKCU\\").ok_or_else(invalid)?;
    let tx = Transaction::new()?;
    let exe = Path::new(row.target.trim_matches('"'));
    super::absent(exe)?;
    write_tree(key, &manifest.tree, &tx)?;
    if snapshot(key, &tx)? != manifest.tree {
        return Err(invalid());
    }
    tx.commit()
}
