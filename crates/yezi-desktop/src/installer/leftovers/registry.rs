//! Only restore a locally recorded snapshot into an absent key. Never execute a .reg file.
use super::super::History;
use super::{check_node, pin_path, random_id, root};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use winreg::{enums::*, transaction::Transaction, RegKey, RegValue};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Node {
    values: Vec<(String, u32, Vec<u8>)>,
    children: Vec<(String, Node)>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    record: History,
    sha256: String,
    tree: Node,
}

fn safe(s: &str) -> io::Result<()> {
    if s.contains(['\0', '\n', '\r', ']', '[']) {
        return Err(io::Error::other("无法安全导出注册表名称"));
    }
    Ok(())
}
fn read(
    key: &RegKey,
    tx: &Transaction,
    depth: usize,
    budget: &mut usize,
    bytes: &mut usize,
) -> io::Result<Node> {
    check_node(depth, budget)?;
    let mut node = Node {
        values: vec![],
        children: vec![],
    };
    for v in key.enum_values() {
        let (name, value) = v?;
        safe(&name)?;
        check_node(depth, budget)?;
        *bytes = bytes
            .checked_sub(value.bytes.len() + name.len())
            .ok_or_else(|| io::Error::other("注册表项过大"))?;
        if value.vtype == REG_LINK {
            return Err(io::Error::other("注册表链接"));
        }
        node.values
            .push((name, value.vtype as u32, value.bytes.into_owned()));
    }
    for n in key.enum_keys() {
        let name = n?;
        safe(&name)?;
        let child = key.open_subkey_transacted_with_options_flags(
            &name,
            tx,
            REG_OPTION_OPEN_LINK,
            KEY_READ,
        )?;
        node.children
            .push((name, read(&child, tx, depth + 1, budget, bytes)?));
    }
    node.children.sort_by(|a, b| a.0.cmp(&b.0));
    node.values.sort();
    Ok(node)
}

fn snapshot(key: &str, tx: &Transaction) -> io::Result<Node> {
    let k = root(false).open_subkey_transacted_with_options_flags(
        key,
        tx,
        REG_OPTION_OPEN_LINK,
        KEY_READ,
    )?;
    read(&k, tx, 0, &mut 5000, &mut (4 * 1024 * 1024))
}

fn hash(tree: &Node) -> io::Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(tree)?).into())
}

pub(super) fn fingerprint(key: &str) -> io::Result<[u8; 32]> {
    hash(&snapshot(key, &Transaction::new()?)?)
}

fn render(tree: &Node, path: &str, out: &mut String) {
    out.push_str(&format!("[HKEY_CURRENT_USER\\{path}]\r\n"));
    for (name, kind, data) in &tree.values {
        let label = if name.is_empty() {
            "@".into()
        } else {
            format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
        };
        out.push_str(&format!("{label}=hex({kind:x}):"));
        for (i, b) in data.iter().enumerate() {
            if i > 0 {
                out.push(',');
                if i % 24 == 0 {
                    out.push_str("\\\r\n  ")
                }
            }
            out.push_str(&format!("{b:02x}"));
        }
        out.push_str("\r\n")
    }
    out.push_str("\r\n");
    for (n, child) in &tree.children {
        render(child, &format!("{path}\\{n}"), out)
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = fs::File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    if fs::read(path)? != bytes {
        return Err(io::Error::other("备份校验失败"));
    }
    Ok(())
}

fn remove_tree(key: &str, tree: &Node, tx: &Transaction) -> io::Result<()> {
    for (n, sub) in &tree.children {
        remove_tree(&format!("{key}\\{n}"), sub, tx)?
    }
    root(false).delete_subkey_transacted(key, tx)
}

pub(super) fn clean(
    base: &Path,
    mut record: History,
    key: &str,
    expected: &[u8; 32],
    mut save: impl FnMut(&History) -> io::Result<()>,
) -> io::Result<()> {
    let tx = Transaction::new()?;
    let tree = snapshot(key, &tx)?;
    if hash(&tree)? != *expected {
        return Err(io::Error::other("注册表已变化"));
    }
    let _base = pin_path(base, true)?;
    let id = format!(
        "{}-{}-{}",
        record.created,
        hex::encode(&Sha256::digest(&record.app_id)[..6]),
        random_id()?
    );
    let dir = base.join(&id);
    fs::create_dir(&dir)?;
    let _pins = pin_path(&dir, false)?;
    let mut text = String::from("\u{feff}Windows Registry Editor Version 5.00\r\n\r\n");
    render(&tree, key, &mut text);
    let bytes: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let path = dir.join("001.reg");
    write_new(&path, &bytes)?;
    record.id = id;
    record.target = format!("HKCU\\{key}");
    record.backup = Some(path.to_string_lossy().into_owned());
    record.status = "exported".into();
    let manifest = Manifest {
        record: record.clone(),
        tree,
        sha256: hex::encode(Sha256::digest(&bytes)),
    };
    let json = serde_json::to_vec(&manifest)?;
    write_new(&dir.join("manifest.json"), &json)?;
    record.digest = Some(hex::encode(Sha256::digest(&json)));
    save(&record)?;
    if snapshot(key, &tx)? != manifest.tree {
        return Err(io::Error::other("备份期间注册表已变化"));
    }
    remove_tree(key, &manifest.tree, &tx)?;
    tx.commit()?;
    record.status = "removed".into();
    save(&record)
}

fn write_tree(key: &str, node: &Node, tx: &Transaction) -> io::Result<()> {
    let (k, disposition) = root(false).create_subkey_transacted(key, tx)?;
    if disposition != REG_CREATED_NEW_KEY {
        return Err(io::Error::other("注册表项已存在，拒绝覆盖"));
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
            REG_RESOURCE_LIST,
            REG_FULL_RESOURCE_DESCRIPTOR,
            REG_RESOURCE_REQUIREMENTS_LIST,
            REG_QWORD,
        ]
        .into_iter()
        .find(|t| t.clone() as u32 == *kind)
        .ok_or_else(|| io::Error::other("不支持的注册表类型"))?;
        k.set_raw_value(
            name,
            &RegValue {
                vtype,
                bytes: bytes.clone().into(),
            },
        )?;
    }
    for (n, child) in &node.children {
        write_tree(&format!("{key}\\{n}"), child, tx)?
    }
    Ok(())
}

pub(super) fn restore(base: &Path, record: &History) -> io::Result<()> {
    let bad = || io::Error::other("备份已改变或目标无效");
    if !record
        .id
        .bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err(bad());
    }
    let name = record
        .target
        .strip_prefix("HKCU\\Software\\")
        .filter(|s| super::valid_name(s))
        .ok_or_else(bad)?;
    let dir = base.join(&record.id);
    let _pins = pin_path(&dir, false)?;
    for file in ["001.reg", "manifest.json"] {
        let meta = fs::symlink_metadata(dir.join(file))?;
        if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
            return Err(bad());
        }
    }
    let bytes = fs::read(dir.join("manifest.json"))?;
    if Some(hex::encode(Sha256::digest(&bytes))) != record.digest {
        return Err(bad());
    }
    let m: Manifest = serde_json::from_slice(&bytes)?;
    if m.record.id != record.id
        || m.record.target != record.target
        || m.sha256 != hex::encode(Sha256::digest(fs::read(dir.join("001.reg"))?))
    {
        return Err(bad());
    }
    let key = format!("Software\\{name}");
    let tx = Transaction::new()?;
    write_tree(&key, &m.tree, &tx)?;
    if snapshot(&key, &tx)? != m.tree {
        return Err(bad());
    }
    tx.commit()
}
