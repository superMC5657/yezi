//! Platform-independent decisions used at both Windows preview and commit.
#[path = "journal.rs"]
pub(super) mod journal;
use rusqlite::{params, Result};
use yezi_db::Database;
pub(super) fn local_path(s: &str) -> bool {
    matches!(s.as_bytes(),[letter,b':',b'\\',..] if letter.is_ascii_alphabetic())
        && s[3..].split('\\').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "~:/?*<>|\"".contains(c))
                && !matches!(
                    stem.as_str(),
                    "NUL" | "AUX" | "CON" | "PRN" | "CONIN$" | "CONOUT$"
                )
                && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem[3..].chars().count() == 1)
        })
}

// A content match is only useful within the installation-time allowlist.
// Unexpected data, even a single unknown file, blocks the entire directory.
pub(super) fn owned_child(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "license" | "license.txt" | "license.md" | "readme" | "readme.txt" | "readme.md"
    )
}

pub(super) fn advance(db: &Database, id: &str, old: &str, new: &str) -> Result<()> {
    if db.exec_write(
        "UPDATE uninstall_history SET detail=?3 WHERE id=?1 AND kind='scan' AND detail=?2",
        params![id, old, new],
    )? != 1
    {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Node {
    pub values: Vec<(String, u32, Vec<u8>)>,
    pub children: Vec<(String, Node)>,
}
pub(super) const LIMIT: usize = 4 * 1024 * 1024;

fn invalid() -> io::Error {
    io::Error::other("注册表身份冲突、数据无法还原或超过安全预算")
}
pub(super) struct Budget {
    nodes: usize,
    bytes: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            nodes: 5000,
            bytes: LIMIT,
        }
    }
}
impl Budget {
    pub(super) fn debit(&mut self, name: &str, data: usize, depth: usize) -> io::Result<()> {
        if depth > 16
            || name.contains(['\0', '\n', '\r', ']', '['])
            || name.chars().any(char::is_control)
            || name.encode_utf16().count() > 16383
            || data > LIMIT / 4
        {
            return Err(invalid());
        }
        self.nodes = self.nodes.checked_sub(1).ok_or_else(invalid)?;
        self.bytes = self
            .bytes
            .checked_sub(name.encode_utf16().count() * 2 + data)
            .ok_or_else(invalid)?;
        Ok(())
    }
}

impl Node {
    pub(super) fn product(&self, exe: &str) -> io::Result<()> {
        self.validate()?;
        let mut matched = false;
        let (dir, _) = exe.rsplit_once('\\').ok_or_else(invalid)?;
        if !local_path(exe) {
            return Err(invalid());
        }
        for (name, kind, bytes) in &self.values {
            let field = name.to_ascii_lowercase();
            let is_file = matches!(
                field.as_str(),
                "executablepath" | "applicationpath" | "path" | "executable" | "exepath"
            );
            let is_dir = matches!(
                field.as_str(),
                "installlocation" | "installdir" | "installpath"
            );
            if !is_file && !is_dir {
                if field.contains("path")
                    || field.contains("command")
                    || field.contains("uninstall")
                    || field.contains("executable")
                    || field.contains("icon")
                {
                    return Err(invalid());
                }
                continue;
            }
            if *kind != 1 || !bytes.len().is_multiple_of(2) || !bytes.ends_with(&[0, 0]) {
                return Err(invalid());
            }
            let raw: Vec<_> = bytes[..bytes.len() - 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect();
            let s = String::from_utf16(&raw).map_err(|_| invalid())?;
            let value = s
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(&s);
            if value != if is_dir { dir } else { exe } {
                return Err(invalid());
            }
            matched |= is_file;
        }
        if !matched {
            return Err(invalid());
        }
        for (name, child) in &self.children {
            if !matches!(
                name.to_ascii_lowercase().as_str(),
                "settings" | "preferences" | "options"
            ) {
                return Err(invalid());
            }
            child.product(exe)?;
        }
        Ok(())
    }
    pub(super) fn validate(&self) -> io::Result<()> {
        fn walk(tree: &Node, name: &str, depth: usize, budget: &mut Budget) -> io::Result<()> {
            budget.debit(name, 0, depth)?;
            for (label, kind, data) in &tree.values {
                budget.debit(label, data.len(), depth)?;
                match *kind {
                    0 | 1 | 2 | 3 | 7 => (),
                    4 | 5 if data.len() == 4 => (),
                    11 if data.len() == 8 => (),
                    _ => return Err(invalid()),
                }
            }
            for (key, sub) in &tree.children {
                if key.is_empty() || key.contains('\\') || key.encode_utf16().count() > 255 {
                    return Err(invalid());
                }
                walk(sub, key, depth + 1, budget)?;
            }
            Ok(())
        }
        walk(self, "", 0, &mut Budget::default())
    }

    pub(super) fn export(&self, key: &str) -> io::Result<Vec<u8>> {
        self.validate()?;
        fn render(tree: &Node, path: &str, out: &mut String) -> io::Result<()> {
            use std::fmt::Write;
            if path.encode_utf16().count() > 1024 || path.contains(['[', ']', '\n', '\r', '\0']) {
                return Err(invalid());
            }
            write!(out, "[HKEY_CURRENT_USER\\{path}]\r\n").map_err(|_| invalid())?;
            for (name, kind, data) in &tree.values {
                let label = if name.is_empty() {
                    "@".into()
                } else {
                    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
                };
                write!(out, "{label}=hex({kind:x}):").map_err(|_| invalid())?;
                for (i, b) in data.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        if i % 24 == 0 {
                            out.push_str("\\\r\n  ");
                        }
                    }
                    write!(out, "{b:02x}").map_err(|_| invalid())?;
                }
                out.push_str("\r\n");
            }
            out.push_str("\r\n");
            if out.len() > LIMIT * 5 {
                return Err(invalid());
            }
            for (n, child) in &tree.children {
                render(child, &format!("{path}\\{n}"), out)?;
            }
            Ok(())
        }
        let mut text = String::from("\u{feff}Windows Registry Editor Version 5.00\r\n\r\n");
        render(self, key, &mut text)?;
        Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_paths_exclude_ambiguous_windows_spellings() {
        assert!(local_path(r"D:\bin\jg.exe"));
        for path in [
            r"D:\",
            r"C:relative",
            r"..\jg.exe",
            r"C:\.\jg",
            r"C:\a\..\b",
            r"C:\BIN~1\a",
            r"C:\a:b",
            r"\\server\share",
            r"\\?\C:\a",
            r"C:\a.",
            r"C:\a ",
            r"C:\nul.txt",
            r"C:\bin\\a",
            r"C:\x/y",
        ] {
            assert!(!local_path(path), "{path}");
        }
    }
    #[test]
    fn same_directory_never_grants_ownership_of_scripts_or_user_data() {
        for name in [
            "other.cmd",
            "run.bat",
            "install.ps1",
            "other.exe",
            "run.com",
            "app.lnk",
            "state.json",
            "git",
            "personal.txt",
            "hidden.dll",
        ] {
            assert!(!owned_child(name), "{name}");
        }
        assert!(owned_child("LICENSE.txt"));
    }
    #[test]
    fn rescan_in_another_runtime_rejects_old_permission() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let a = Database::open(&path).unwrap();
        let b = Database::open(&path).unwrap();
        a.save_uninstall_history("scan-1", "scan", "a").unwrap();
        b.durable(|| advance(&b, "scan-1", "a", "b")).unwrap();
        assert!(a.durable(|| advance(&a, "scan-1", "a", "claimed")).is_err());
        b.durable(|| advance(&b, "scan-1", "b", "claimed")).unwrap();
        assert!(b.durable(|| advance(&b, "scan-1", "b", "claimed")).is_err());
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    const EXE: &str = r"C:\Apps\Atlas\Atlas.exe";
    fn path(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }
    fn product() -> Node {
        Node {
            values: vec![("ExecutablePath".into(), 1, path(EXE))],
            children: vec![],
        }
    }
    #[test]
    fn every_identity_field_and_subtree_must_belong_to_the_product() {
        let mut tree = product();
        tree.product(EXE).unwrap();
        tree.values
            .push(("Path".into(), 1, path(r"C:\Other\App.exe")));
        assert!(tree.product(EXE).is_err());
        tree.values.pop();
        tree.children.push(("OtherProgram".into(), product()));
        assert!(tree.product(EXE).is_err());
    }
    #[test]
    fn key_names_count_even_when_the_value_budget_is_full() {
        let mut tree = Node {
            values: vec![],
            children: vec![],
        };
        for _ in 0..4 {
            tree.values.push((String::new(), 3, vec![0; LIMIT / 4]));
        }
        tree.validate().unwrap();
        tree.children.push(("Additional".into(), product()));
        assert!(tree.validate().is_err());
    }

    #[test]
    fn original_bytes_and_types_survive_export_validation() {
        let mut tree = product();
        tree.values.extend([
            ("".into(), 1, vec![0, 0]),
            ("a\"\\中文".into(), 3, vec![0, 0xff]),
            ("Multi".into(), 7, path("a\0b\0")),
            ("Expand".into(), 2, path("%TEMP%")),
            ("Long".into(), 11, 42u64.to_le_bytes().to_vec()),
            ("Number".into(), 4, 42u32.to_le_bytes().to_vec()),
        ]);
        let bytes = tree.export(r"Software\Atlas").unwrap();
        assert!(bytes.starts_with(&[0xff, 0xfe]));
        let s = String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(s.contains("@=hex(1):00,00") && s.contains(r#""a\"\\中文"=hex(3):00,ff"#));
        let recovered: Node = serde_json::from_slice(&serde_json::to_vec(&tree).unwrap()).unwrap();
        assert_eq!(tree, recovered);
        tree.values.push(("unknown".into(), 1234, vec![]));
        assert!(tree.export(r"Software\Atlas").is_err());
    }
}
