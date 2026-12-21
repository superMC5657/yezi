//! User PATH editing preserves the original registry value, including raw
//! UTF-16, its type, delimiters, and unexpanded variables. This module owns
//! no machine-level environment writes.
use crate::AppResult;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const LIMIT: usize = 32_766;
const STALE: &str = "用户 PATH 已变化，请重新预览；不会覆盖当前值";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Value {
    kind: u32,
    bytes: Vec<u8>,
}
type Raw = Option<Value>;

fn decode(raw: &Raw) -> AppResult<(u32, String)> {
    let Some(value) = raw else {
        return Ok((EXPAND_SZ, String::new()));
    };
    if !matches!(value.kind, SZ | EXPAND_SZ)
        || value.bytes.len() > LIMIT
        || value.bytes.len() < 2
        || !value.bytes.len().is_multiple_of(2)
        || !value.bytes.ends_with(&[0, 0])
    {
        return Err("PATH 注册表值的类型或编码无法验证".into());
    }
    let text = String::from_utf16(
        &value.bytes[..value.bytes.len() - 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|w| u16::from_le_bytes([w[0], w[1]]))
            .collect::<Vec<_>>(),
    )
    .map_err(|_| "PATH 注册表值的编码无法验证")?;
    if text.contains('\0') {
        return Err("PATH 注册表值含嵌入空字符".into());
    }
    Ok((value.kind, text))
}

fn encode(kind: u32, text: &str) -> AppResult<Value> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    if bytes.len() > LIMIT {
        return Err("PATH 长度超出安全上限".into());
    }
    Ok(Value { kind, bytes })
}

fn stamp(raw: &Raw) -> AppResult<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(raw)?)))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Owned {
    entry: String,
    live: String,
    state: State,
    original_missing: bool,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    Active,
    Adding,
    Removing,
}

fn alter(raw: &Raw, entry: &str, owned: Option<&Owned>, remove: bool) -> AppResult<(Raw, Owned)> {
    if entry.is_empty() || entry.contains([';', '%', '"', '\0']) {
        return Err("命令目录无法安全写入 PATH".into());
    }
    let (kind, text) = decode(raw)?;
    if remove {
        let owned = owned
            .filter(|r| r.state == State::Active && r.entry == entry)
            .ok_or("没有专属 PATH 条目的有效记录")?;
        if stamp(raw)? != owned.live {
            return Err(STALE.into());
        }
        let mut parts: Vec<_> = text.split(';').collect();
        let mut matches = parts.iter().enumerate().filter(|(_, p)| **p == entry);
        let index = matches.next().ok_or(STALE)?.0;
        if matches.next().is_some() {
            return Err(STALE.into());
        }
        parts.remove(index);
        let next = if parts.is_empty() && owned.original_missing {
            None
        } else {
            Some(encode(kind, &parts.join(";"))?)
        };
        Ok((next, owned.clone()))
    } else {
        if owned.is_some() {
            return Err("此安装已有 PATH 接入或待核对记录".into());
        }
        if text.split(';').any(|p| equivalent(p, entry)) {
            return Err("PATH 已包含等价目录，不接管用户条目".into());
        }
        let first = text.is_empty();
        let next = Some(encode(
            kind,
            &if first {
                entry.to_owned()
            } else {
                format!("{text};{entry}")
            },
        )?);
        let row = Owned {
            entry: entry.into(),
            live: stamp(&next)?,
            state: State::Adding,
            original_missing: raw.is_none(),
        };
        Ok((next, row))
    }
}

fn windows_separators(s: &str) -> String {
    s.replace('/', r"\")
}

fn equivalent(a: &str, b: &str) -> bool {
    let form = |s: &str| {
        windows_separators(
            s.trim()
                .trim_matches('"')
                .trim_end_matches(['\\', '/', '.', ' ']),
        )
        .to_uppercase()
    };
    form(a) == form(b)
}

fn unsettled(entry: &str) -> String {
    format!("用户 PATH 待核对：{entry}。请在 Windows「编辑帐户的环境变量」的用户 Path 中核对；若不再需要此目录，手动移除此项及指向同一目录的别名后重试。保留其他条目，不要修改系统 Path。仍可按完整路径启动。")
}

fn active_note(key: &str, raw: &str, selected: bool, overlaps: bool) -> AppResult<Option<Owned>> {
    if overlaps && !selected {
        return Err(format!("另一个安装仍引用此命令目录。{}", unsettled(key)).into());
    }
    match serde_json::from_str::<Owned>(raw) {
        Ok(note) if note.state == State::Active && note.entry == key => Ok(Some(note)),
        _ if selected => Err(unsettled(key).into()),
        _ => Ok(None),
    }
}

type Revision = (String, String, String);
fn refresh(
    owned: &mut Owned,
    next: &str,
    peers: Vec<(String, String, Owned)>,
) -> AppResult<Vec<Revision>> {
    let missing =
        owned.original_missing || peers.iter().any(|(_, _, other)| other.original_missing);
    owned.original_missing = missing;
    owned.live = next.to_owned();
    peers
        .into_iter()
        .map(|(id, old, mut other)| {
            other.live = next.to_owned();
            other.original_missing = missing;
            Ok((id, old, serde_json::to_string(&other)?))
        })
        .collect()
}

// Journaling only fingerprints and exact metadata changes, never the old
// environment bytes. Recovery is observation + database CAS, not replay.
#[derive(Serialize, Deserialize)]
struct Journal {
    before: String,
    prior: Option<String>,
    peers: Vec<Revision>,
}

#[derive(Debug, PartialEq, Eq)]
enum Observed {
    Before,
    After,
    Diverged,
}

fn observed(raw: &Raw, owned: &Owned, journal: Option<&Journal>) -> AppResult<Observed> {
    let (_, text) = decode(raw)?;
    let actual = stamp(raw)?;
    if journal.is_some_and(|j| actual == j.before) {
        return Ok(Observed::Before);
    }
    if actual == owned.live {
        let mut matching = text
            .split(';')
            .filter(|part| equivalent(part, &owned.entry));
        let first = matching.next();
        if (owned.state == State::Adding
            && first == Some(owned.entry.as_str())
            && matching.next().is_none())
            || (owned.state == State::Removing && first.is_none())
        {
            return Ok(Observed::After);
        }
    }
    Ok(Observed::Diverged)
}

#[derive(Debug)]
enum CommitError {
    Unchanged(crate::AppError),
    Uncertain(crate::AppError),
}

trait Adapter {
    fn read(&self) -> AppResult<Raw>;
    fn compare_exchange(&self, before: &Raw, after: &Raw) -> Result<(), CommitError>;
}
fn commit(host: &impl Adapter, before: &Raw, after: &Raw) -> Result<(), CommitError> {
    host.compare_exchange(before, after)?;
    if &host.read().map_err(CommitError::Uncertain)? != after {
        return Err(CommitError::Uncertain(
            "PATH 已提交但后验值不同，请核对；不会回写旧值".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Memory(RefCell<Raw>);
    impl Adapter for Memory {
        fn read(&self) -> AppResult<Raw> {
            Ok(self.0.borrow().clone())
        }
        fn compare_exchange(&self, before: &Raw, after: &Raw) -> Result<(), CommitError> {
            if &*self.0.borrow() != before {
                return Err(CommitError::Unchanged(STALE.into()));
            }
            self.0.replace(after.clone());
            Ok(())
        }
    }
    #[test]
    fn only_the_selected_record_requires_a_valid_active_proof() {
        let selected = r"C:\YeZi\selected";
        let peer = r"D:\YeZi\peer";
        let (current, mut peer_note) = alter(&None, peer, None, false).unwrap();
        let pending = serde_json::to_string(&peer_note).unwrap();
        for raw in ["not valid JSON", pending.as_str()] {
            assert!(active_note(peer, raw, false, false).unwrap().is_none());
            assert!(active_note(peer, raw, true, true).is_err());
            assert!(active_note(peer, raw, false, true).is_err());
            let (next, _) = alter(&current, selected, None, false).unwrap();
            assert_eq!(decode(&next).unwrap().1, format!("{peer};{selected}"));
        }
        peer_note.state = State::Active;
        let active = serde_json::to_string(&peer_note).unwrap();
        assert_eq!(
            active_note(peer, &active, true, true).unwrap(),
            Some(peer_note)
        );
        assert!(active_note(selected, &active, true, true).is_err());
        assert_eq!(windows_separators("C:/YeZi/tool"), r"C:\YeZi\tool");
        assert!(equivalent("C:/YeZi/tool", r"C:\YeZi\tool"));
    }

    #[test]
    fn pending_add_and_remove_observe_before_after_or_divergence_without_writing() {
        let entry = r"C:\YeZi\tool";
        let original = Some(encode(EXPAND_SZ, r"%USERPROFILE%\bin;;C:\Windows").unwrap());
        let (added, mut note) = alter(&original, entry, None, false).unwrap();
        let add = Journal {
            before: stamp(&original).unwrap(),
            prior: None,
            peers: vec![],
        };
        let unrelated = Some(encode(SZ, r"D:\Manual").unwrap());
        for (raw, result) in [
            (&original, Observed::Before),
            (&added, Observed::After),
            (&unrelated, Observed::Diverged),
        ] {
            let reg = Memory(RefCell::new(raw.clone()));
            assert_eq!(
                observed(&reg.read().unwrap(), &note, Some(&add)).unwrap(),
                result
            );
            assert_eq!(&reg.read().unwrap(), raw);
        }
        note.state = State::Active;
        let serialized = serde_json::to_string(&note).unwrap();
        let (removed, mut tombstone) = alter(&added, entry, Some(&note), true).unwrap();
        tombstone.live = stamp(&removed).unwrap();
        tombstone.state = State::Removing;
        let remove = Journal {
            before: stamp(&added).unwrap(),
            prior: Some(serialized),
            peers: vec![],
        };
        assert_eq!(
            observed(&added, &tombstone, Some(&remove)).unwrap(),
            Observed::Before
        );
        assert_eq!(
            observed(&removed, &tombstone, Some(&remove)).unwrap(),
            Observed::After
        );
        assert_eq!(
            observed(&unrelated, &tombstone, Some(&remove)).unwrap(),
            Observed::Diverged
        );
        assert_eq!(
            observed(&added, &tombstone, None).unwrap(),
            Observed::Diverged
        );
    }
    #[test]
    fn competing_user_change_is_not_overwritten() {
        let original = Some(encode(EXPAND_SZ, r"%USERPROFILE%\bin;C:\Windows").unwrap());
        let competing = Some(encode(SZ, r"C:\Other;C:\Windows").unwrap());
        let env = Memory(RefCell::new(competing.clone()));
        let (next, _) = alter(&original, r"C:\YeZi\tool", None, false).unwrap();
        match commit(&env, &original, &next) {
            Err(CommitError::Unchanged(e)) => assert_eq!(e.to_string(), STALE),
            other => panic!("unexpected result: {other:?}"),
        }
        assert_eq!(env.read().unwrap(), competing);
    }
    #[test]
    fn add_and_revoke_preserve_type_and_existing_literal_entries() {
        let old = Some(encode(EXPAND_SZ, r#"%USERPROFILE%\bin;;"D:\工具\bin";"#).unwrap());
        let env = Memory(RefCell::new(old.clone()));
        let entry = r"C:\YeZi\tool";
        let (new, mut owned) = alter(&old, entry, None, false).unwrap();
        assert_eq!(
            decode(&new).unwrap(),
            (
                EXPAND_SZ,
                format!(r#"%USERPROFILE%\bin;;"D:\工具\bin";;{entry}"#)
            )
        );
        commit(&env, &old, &new).unwrap();
        owned.state = State::Active;
        let (undo, _) = alter(&new, entry, Some(&owned), true).unwrap();
        assert_eq!(undo, old);
        commit(&env, &new, &undo).unwrap();
    }
    #[test]
    fn does_not_claim_user_entry_or_revoke_after_user_reorder() {
        let entry = r"C:\YeZi\tool";
        let value = Some(encode(SZ, r"C:/YEZI/TOOL/").unwrap());
        assert!(alter(&value, entry, None, false).is_err());
        let value = Some(encode(SZ, r"D:\other").unwrap());
        let (new, mut owned) = alter(&value, entry, None, false).unwrap();
        let (kind, text) = decode(&new).unwrap();
        owned.state = State::Active;
        assert!(alter(&new, entry, Some(&owned), false).is_err());
        let reversed =
            Some(encode(kind, &text.split(';').rev().collect::<Vec<_>>().join(";")).unwrap());
        assert!(alter(&reversed, entry, Some(&owned), true).is_err());
    }

    #[test]
    fn change_after_commit_is_reported_without_reverting_user_edits() {
        struct Reordered(Raw);
        impl Adapter for Reordered {
            fn read(&self) -> AppResult<Raw> {
                Ok(self.0.clone())
            }
            fn compare_exchange(&self, _: &Raw, _: &Raw) -> Result<(), CommitError> {
                Ok(())
            }
        }
        let replaced = Some(encode(SZ, r"D:\my\bin").unwrap());
        let env = Reordered(replaced.clone());
        let (next, _) = alter(&None, r"C:\YeZi\tool", None, false).unwrap();
        match commit(&env, &None, &next) {
            Err(CommitError::Uncertain(e)) => assert!(e.to_string().contains("后验值不同")),
            other => panic!("unexpected result: {other:?}"),
        }
        assert_eq!(env.read().unwrap(), replaced);
    }

    #[test]
    fn multiple_owned_directories_can_be_removed_in_either_order() {
        for order in [false, true] {
            let a = r"C:\YeZi\a";
            let b = r"C:\YeZi\b";
            let (first, mut record_a) = alter(&None, a, None, false).unwrap();
            record_a.state = State::Active;
            let (second, mut record_b) = alter(&first, b, None, false).unwrap();
            record_b.state = State::Active;
            let updated = refresh(
                &mut record_b,
                &stamp(&second).unwrap(),
                vec![("a".into(), String::new(), record_a)],
            )
            .unwrap();
            let record_a: Owned = serde_json::from_str(&updated[0].2).unwrap();
            let (a, b, x, y) = if order {
                (a, b, record_a, record_b)
            } else {
                (b, a, record_b, record_a)
            };
            let (third, mut removed) = alter(&second, a, Some(&x), true).unwrap();
            assert_eq!(decode(&third).unwrap().1, b);
            let updates = refresh(
                &mut removed,
                &stamp(&third).unwrap(),
                vec![("kept".into(), String::new(), y)],
            )
            .unwrap();
            let retained = serde_json::from_str(&updates[0].2).unwrap();
            assert_eq!(alter(&third, b, Some(&retained), true).unwrap().0, None);
        }
    }
    #[test]
    fn missing_and_empty_values_are_not_conflated() {
        let entry = r"C:\YeZi\tool";
        for start in [None, Some(encode(SZ, "").unwrap())] {
            let (new, mut owned) = alter(&start, entry, None, false).unwrap();
            owned.state = State::Active;
            assert_eq!(alter(&new, entry, Some(&owned), true).unwrap().0, start);
        }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::installer::{coordination::InstallLockGuard, leftovers, paths, InstallerHost};
    use rusqlite::params;
    use std::{
        fs::{self, File},
        io,
        path::{Path, PathBuf},
    };
    use winreg::{enums::*, transaction::Transaction, RegKey, RegValue};
    use yezi_db::{lifecycle::Installation, Database};

    const USER: &str = "Environment";
    const MACHINE: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const RESOURCE: &str = r"HKCU\Environment";
    const CONFLICT: &str = "无法排除同名命令或等价 PATH：请选择其他名称，或按完整路径启动";

    fn lookup(k: &RegKey, name: &str) -> AppResult<Raw> {
        use windows_sys::Win32::{
            Foundation::ERROR_FILE_NOT_FOUND, System::Registry::RegQueryValueExW,
        };
        let mut bytes = vec![0u8; LIMIT];
        let mut len = bytes.len() as u32;
        let mut kind = 0u32;
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        // SAFETY: live key, NUL-terminated value name and sized output buffer.
        let status = unsafe {
            RegQueryValueExW(
                k.raw_handle() as _,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut len,
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(None),
            0 if len as usize <= bytes.len() => {
                bytes.truncate(len as usize);
                Ok(Some(Value { kind, bytes }))
            }
            _ => Err(io::Error::from_raw_os_error(status as i32).into()),
        }
    }

    fn read(k: &RegKey) -> AppResult<Raw> {
        if lookup(k, "SymbolicLinkValue")?.is_some() {
            return Err("环境注册表项是链接".into());
        }
        let raw = lookup(k, "Path")?;
        decode(&raw)?;
        Ok(raw)
    }

    fn user() -> AppResult<RegKey> {
        Ok(
            RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_options_flags(
                USER,
                REG_OPTION_OPEN_LINK,
                KEY_READ,
            )?,
        )
    }

    fn machine() -> AppResult<RegKey> {
        Ok(
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_options_flags(
                MACHINE,
                REG_OPTION_OPEN_LINK,
                KEY_READ | KEY_WOW64_64KEY,
            )?,
        )
    }

    struct Registry<'a> {
        path: &'a Path,
        remove: bool,
        context: &'a String,
    }

    impl Adapter for Registry<'_> {
        fn read(&self) -> AppResult<Raw> {
            read(&user()?)
        }
        fn compare_exchange(&self, before: &Raw, after: &Raw) -> Result<(), CommitError> {
            let tx = Transaction::new().map_err(|e| CommitError::Unchanged(e.into()))?;
            (|| -> AppResult<()> {
                let key = RegKey::predef(HKEY_CURRENT_USER)
                    .open_subkey_transacted_with_options_flags(
                        USER,
                        &tx,
                        REG_OPTION_OPEN_LINK,
                        KEY_READ | KEY_SET_VALUE,
                    )?;
                if &read(&key)? != before
                    || &search_context(self.path, before, self.remove)? != self.context
                {
                    return Err(STALE.into());
                }
                strict_shape(self.path, self.remove)?;
                if let Some(v) = after {
                    key.set_raw_value(
                        "Path",
                        &RegValue {
                            vtype: if v.kind == SZ { REG_SZ } else { REG_EXPAND_SZ },
                            bytes: v.bytes.clone().into(),
                        },
                    )?;
                } else {
                    key.delete_value("Path")?;
                }
                // The transaction never overwrites an unexpected value. Verify
                // both the staged bytes and the independent committed snapshot as
                // the last checks before commit. No nontransactional fallback.
                if &read(&key)? != after || &self.read()? != before {
                    return Err(STALE.into());
                }
                Ok(())
            })()
            .map_err(CommitError::Unchanged)?;
            tx.commit().map_err(|e| CommitError::Uncertain(e.into()))
        }
    }

    fn known_folder(folder: &windows_sys::core::GUID) -> AppResult<String> {
        use windows_sys::Win32::{
            Globalization::lstrlenW, System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath,
        };
        let mut out = std::ptr::null_mut();
        // SAFETY: task-allocated UTF-16 output is read before it is freed.
        unsafe {
            let hr = SHGetKnownFolderPath(folder, 0, std::ptr::null_mut(), &mut out);
            if out.is_null() {
                return Err(CONFLICT.into());
            }
            let value = if hr == 0 {
                String::from_utf16(std::slice::from_raw_parts(out, lstrlenW(out) as usize))
                    .map_err(|_| CONFLICT)
            } else {
                Err(CONFLICT)
            };
            CoTaskMemFree(out.cast());
            Ok(value?)
        }
    }

    fn windows_dir() -> AppResult<String> {
        known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Windows)
    }

    fn expand(text: &str) -> AppResult<String> {
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_ProgramFiles,
            FOLDERID_ProgramFilesX86, FOLDERID_RoamingAppData,
        };
        let mut tokens = text.split('%');
        let mut out = tokens.next().unwrap_or_default().to_owned();
        while let Some(name) = tokens.next() {
            let suffix = tokens.next().ok_or(CONFLICT)?;
            let value = match name.to_ascii_lowercase().as_str() {
                "systemroot" | "windir" => windows_dir()?,
                "userprofile" => known_folder(&FOLDERID_Profile)?,
                "localappdata" => known_folder(&FOLDERID_LocalAppData)?,
                "appdata" => known_folder(&FOLDERID_RoamingAppData)?,
                "programfiles" => known_folder(&FOLDERID_ProgramFiles)?,
                "programfiles(x86)" => known_folder(&FOLDERID_ProgramFilesX86)?,
                "systemdrive" => windows_dir()?.get(..2).ok_or(CONFLICT)?.to_owned(),
                _ => return Err(CONFLICT.into()),
            };
            // Refuse ambiguous shadowing of a well-known variable.
            for key in [user()?, machine()?] {
                if let Some(raw) = lookup(&key, name)? {
                    let (_, specified) = decode(&Some(raw))?;
                    if !equivalent(&specified, &value) {
                        return Err(CONFLICT.into());
                    }
                }
            }
            out.push_str(&value);
            out.push_str(suffix);
        }
        Ok(out)
    }

    fn any_file(path: &Path) -> AppResult<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(CONFLICT.into()),
        }
    }

    fn command_dir(path: &Path, text: &str, extensions: &[String]) -> AppResult<()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        } // Current directory is checked explicitly below.
        let text = text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(text);
        let expanded = windows_separators(&expand(text)?);
        // Never probe network, relative, device or short-name paths.
        if !leftovers::is_local_path(&expanded) {
            return Err(CONFLICT.into());
        }
        let check = Path::new(&expanded);
        let parent = path.parent().ok_or(CONFLICT)?;
        if equivalent(&expanded, parent.to_str().ok_or(CONFLICT)?) {
            return Err(CONFLICT.into());
        }
        use std::os::windows::fs::MetadataExt;
        for ancestor in check.ancestors().collect::<Vec<_>>().into_iter().rev() {
            match fs::symlink_metadata(ancestor) {
                Ok(m) if m.is_dir() && m.file_attributes() & 0x400 == 0 => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                _ => return Err(CONFLICT.into()),
            }
        }
        if equivalent(
            &fs::canonicalize(check)?.to_string_lossy(),
            &fs::canonicalize(parent)?.to_string_lossy(),
        ) {
            return Err(CONFLICT.into());
        }
        let stem = path.file_stem().and_then(|p| p.to_str()).ok_or(CONFLICT)?;
        let plain = check.join(stem);
        if any_file(&plain)? {
            return Err(format!("已有优先命令 {}，未修改 PATH", plain.display()).into());
        }
        for ext in extensions {
            let candidate = check.join(format!("{stem}{ext}"));
            if any_file(&candidate)? {
                return Err(format!("已有优先命令 {}，未修改 PATH", candidate.display()).into());
            }
        }
        Ok(())
    }

    fn search_context(path: &Path, user_path: &Raw, remove: bool) -> AppResult<String> {
        let system = read(&machine()?)?;
        if remove {
            return stamp(&system);
        }
        let mut extensions: Vec<_> = [
            ".COM", ".EXE", ".BAT", ".CMD", ".VBS", ".VBE", ".JS", ".JSE", ".WSF", ".WSH", ".MSC",
            ".PS1",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let process_ext = std::env::var("PATHEXT").unwrap_or_default();
        for text in [
            process_ext,
            decode(&lookup(&user()?, "PATHEXT")?)?.1,
            decode(&lookup(&machine()?, "PATHEXT")?)?.1,
        ] {
            for ext in text.split(';').filter(|s| !s.is_empty()) {
                if ext.len() > 16
                    || !ext.strip_prefix('.').is_some_and(|s| {
                        !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
                {
                    return Err(CONFLICT.into());
                }
                let ext = ext.to_ascii_uppercase();
                if !extensions.contains(&ext) {
                    extensions.push(ext);
                }
            }
        }
        if extensions.len() > 48 {
            return Err(CONFLICT.into());
        }
        let process_path = std::env::var("PATH").map_err(|_| CONFLICT)?;
        let (_, machine_path) = decode(&system)?;
        let (_, user_path) = decode(user_path)?;
        let current = std::env::current_dir()?;
        let windir = windows_dir()?;
        let session = [
            current.to_str().ok_or(CONFLICT)?.to_owned(),
            format!(r"{windir}\System32"),
            format!(r"{windir}\System"),
            windir,
        ];
        for (index, dir) in machine_path
            .split(';')
            .chain(user_path.split(';'))
            .chain(process_path.split(';'))
            .chain(session.iter().map(String::as_str))
            .enumerate()
        {
            if index >= 256 {
                return Err(CONFLICT.into());
            }
            command_dir(path, dir, &extensions)?;
        }
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(
            system,
            process_path,
            extensions,
            session,
        ))?)))
    }

    fn lock(state: &dyn InstallerHost) -> AppResult<InstallLockGuard> {
        let lease = state
            .install_locks()
            .try_acquire("local/yezi-windows-user-path-resource")?;
        lease.lock_registry(RESOURCE)?;
        Ok(lease)
    }

    pub(in crate::installer) fn installation_command_dir<'a>(
        id: &str,
        instance: &Installation,
        path: &'a Path,
    ) -> AppResult<&'a Path> {
        if instance.ownership != "yezi" || instance.layout != "single_file" {
            return Err("此布局需要受控命令入口；请暂用完整路径启动".into());
        }
        let dir = path.parent().ok_or(CONFLICT)?;
        if !paths::placement_dirs(id, None).iter().any(|own| own == dir)
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return Err("不会将自选或共享程序目录加入 PATH，请暂用完整路径启动".into());
        }
        Ok(dir)
    }

    fn eligibility(
        state: &dyn InstallerHost,
        instance: &Installation,
        path: &Path,
        remove: bool,
    ) -> AppResult<(String, Vec<File>)> {
        let id: String = {
            let db = state.db()?;
            let found: String = db
                .query_scalar_opt(
                    "SELECT app_id FROM installation_instances WHERE installation_id=?1",
                    [&instance.installation_id],
                )?
                .ok_or(STALE)?;
            if db.installation(&found)? != *instance
                || !db
                    .get_installed_app(&found)?
                    .is_some_and(|app| Path::new(&app.install_path) == path)
            {
                return Err(STALE.into());
            }
            found
        };
        let dir = installation_command_dir(&id, instance, path)?;
        let mut pins = leftovers::pin_private_command_dir(dir)?;
        // Withdrawing YeZi's own entry never depends on the program's bytes.
        if !remove {
            pins.extend(leftovers::pin_program(
                path,
                instance.file_proof.as_deref().ok_or(CONFLICT)?,
            )?);
        }
        strict_shape(path, remove)?;
        Ok((dir.to_str().ok_or(CONFLICT)?.to_owned(), pins))
    }

    fn strict_shape(path: &Path, remove: bool) -> AppResult<()> {
        if !remove {
            let mut list = fs::read_dir(path.parent().ok_or(CONFLICT)?)?;
            if list.next().transpose()?.is_none_or(|e| e.path() != path) || list.next().is_some() {
                return Err("专属命令目录含有其他文件，不会加入 PATH".into());
            }
        }
        Ok(())
    }

    fn records(db: &Database) -> AppResult<Vec<(String, String, String, String)>> {
        let raw:String=db.query_scalar_opt("SELECT json_group_array(json_array(installation_id,entry,target,proof)) FROM (SELECT * FROM cli_paths ORDER BY installation_id LIMIT 257)",[])?.ok_or(STALE)?;
        let rows: Vec<_> = serde_json::from_str(&raw)?;
        if rows.len() > 256 {
            return Err("用户 PATH 记录过多".into());
        }
        Ok(rows)
    }

    fn directory_identity(path: &Path) -> AppResult<PathBuf> {
        use std::os::windows::fs::MetadataExt;
        let mut existing = None;
        for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            match fs::symlink_metadata(ancestor) {
                Ok(m) if m.is_dir() && m.file_attributes() & 0x400 == 0 => {
                    existing = Some(ancestor);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                _ => return Err(CONFLICT.into()),
            }
        }
        let existing = existing.ok_or(CONFLICT)?;
        // Canonicalize the existing prefix even when the leaf no longer
        // exists. Drive and case aliases may still expose later reinstalls.
        let mut resolved = fs::canonicalize(existing)?;
        let tail = path.strip_prefix(existing).map_err(|_| CONFLICT)?;
        if !tail.as_os_str().is_empty() {
            resolved.push(tail);
        }
        Ok(resolved)
    }

    // Observer-only: unknown aliases are not evidence of absence.
    fn detached(raw: &Raw, entry: &str) -> AppResult<bool> {
        if !leftovers::is_local_path(entry) {
            return Ok(false);
        }
        let (_, text) = decode(raw)?;
        let expected = directory_identity(Path::new(entry))?;
        for part in text.split(';').filter(|p| !p.trim().is_empty()) {
            let raw = part.trim().trim_matches('"');
            let expanded = windows_separators(&expand(raw)?);
            if equivalent(&expanded, entry) || !leftovers::is_local_path(&expanded) {
                return Ok(false);
            }
            let location = directory_identity(Path::new(&expanded))?;
            if equivalent(&expected.to_string_lossy(), &location.to_string_lossy()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn points_at(location: &str, entry: &str, identity: &Path) -> AppResult<bool> {
        if equivalent(location, entry) {
            return Ok(true);
        }
        let normalized = windows_separators(location);
        if !leftovers::is_local_path(&normalized) {
            // Not a directory that this installer could authorize. Do not
            // probe non-local data; still check the companion field.
            return Ok(false);
        }
        Ok(equivalent(
            &directory_identity(Path::new(&normalized))?.to_string_lossy(),
            &identity.to_string_lossy(),
        ))
    }

    pub(in crate::installer) fn reconcile(state: &dyn InstallerHost) -> AppResult<()> {
        let _lease = lock(state)?;
        reconcile_locked(state)
    }

    fn reconcile_locked(state: &dyn InstallerHost) -> AppResult<()> {
        let db = state.db()?;
        let pending = reconcile_pending(&db);
        reconcile_orphans(&db)?;
        pending
    }

    fn reconcile_orphans(db: &Database) -> AppResult<()> {
        let mut raw = None;
        for (id, entry, target, proof) in records(db)? {
            let Ok(note) = serde_json::from_str::<Owned>(&proof) else {
                continue;
            };
            if note.state != State::Active
                || note.entry != entry
                || Some(Path::new(&entry)) != Path::new(&target).parent()
                || db.record_exists(
                    "SELECT 1 FROM installation_instances WHERE installation_id=?1",
                    [&id],
                )?
            {
                continue;
            }
            if raw.is_none() {
                raw = Some(read(&user()?)?);
            }
            let current = raw.as_ref().ok_or(STALE)?;
            if detached(current, &entry).unwrap_or(false) && read(&user()?)? == *current {
                db.durable(|| count(db.exec_write(
                    "DELETE FROM cli_paths WHERE installation_id=?1 AND entry=?2 AND target=?3 AND proof=?4
                     AND NOT EXISTS (SELECT 1 FROM installation_instances i
                                     WHERE i.installation_id=cli_paths.installation_id)",
                    params![id, entry, target, proof],
                )?))?;
            }
        }
        Ok(())
    }

    fn reconcile_pending(db: &Database) -> AppResult<()> {
        for (id, entry, target, raw) in records(db)? {
            match serde_json::from_str::<Owned>(&raw) {
                Ok(note) if note.state == State::Active && note.entry == entry => (),
                note => {
                    if let Err(e) = reconcile_record(db, &id, &entry, &target, &raw, note.ok()) {
                        // Keep unresolved records unchanged; do not treat
                        // them as proof for a newer PATH transaction.
                        log::warn!("{e}");
                    }
                }
            }
        }
        Ok(())
    }

    fn reconcile_record(
        db: &Database,
        id: &str,
        entry: &str,
        target: &str,
        raw: &str,
        note: Option<Owned>,
    ) -> AppResult<()> {
        let ambiguous = || unsettled(entry);
        if Some(Path::new(entry)) != Path::new(target).parent()
            || !leftovers::is_local_path(entry)
            || !leftovers::is_local_path(target)
        {
            return Err(ambiguous().into());
        }
        let value = read(&user()?).map_err(|e| format!("{} {e}", ambiguous()))?;
        let mut peers = vec![];
        let replacement =
            if let Some(mut note) = note.filter(|n| n.state != State::Active && n.entry == entry) {
                #[derive(Deserialize)]
                struct Envelope {
                    journal: Option<Journal>,
                }
                let journal = serde_json::from_str::<Envelope>(raw)
                    .ok()
                    .and_then(|e| e.journal);
                match observed(&value, &note, journal.as_ref())? {
                    Observed::Before => journal.and_then(|j| j.prior),
                    Observed::After if journal.is_some() => {
                        peers = journal.ok_or_else(ambiguous)?.peers;
                        if note.state == State::Adding {
                            note.state = State::Active;
                            Some(serde_json::to_string(&note)?)
                        } else {
                            None
                        }
                    }
                    Observed::After | Observed::Diverged => {
                        // Never claim an entry or rebase peers over an unknown
                        // state, including prior-format journals.
                        if !detached(&value, entry).unwrap_or(false) {
                            return Err(ambiguous().into());
                        }
                        None
                    }
                }
            } else if detached(&value, entry).unwrap_or(false) {
                None
            } else {
                return Err(ambiguous().into());
            };
        let still_current = read(&user()?)? == value;
        if !still_current {
            return Err(ambiguous().into());
        }
        db.durable(|| {
            count(match &replacement {
                Some(proof) => db.exec_write(
                    "UPDATE cli_paths SET proof=?5 WHERE installation_id=?1
                     AND entry=?2 AND target=?3 AND proof=?4",
                    params![id, entry, target, raw, proof],
                )?,
                None => db.exec_write(
                    "DELETE FROM cli_paths WHERE installation_id=?1
                     AND entry=?2 AND target=?3 AND proof=?4",
                    params![id, entry, target, raw],
                )?,
            })?;
            for (peer_id, old, new) in &peers {
                count(db.exec_write(
                    "UPDATE cli_paths SET proof=?3 WHERE installation_id=?1 AND proof=?2",
                    params![peer_id, old, new],
                )?)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    struct Change {
        before: Raw,
        after: Raw,
        owned: Owned,
        old: Option<String>,
        revisions: Vec<Revision>,
        context: String,
        proof: String,
    }

    fn plan(
        state: &dyn InstallerHost,
        i: &Installation,
        path: &Path,
        entry: &str,
        remove: bool,
        revision: &str,
    ) -> AppResult<Change> {
        let before = read(&user()?)?;
        let context = search_context(path, &before, remove)?;
        let live = stamp(&before)?;
        let records = {
            let db = state.db()?;
            records(&db)?
        };
        let identity = directory_identity(Path::new(entry))?;
        let mut old = None;
        let mut owned = None;
        let mut candidates = vec![];
        for (id, key, target, raw) in records {
            let parent = Path::new(&target).parent().and_then(Path::to_str);
            if id == i.installation_id {
                if !equivalent(&key, entry) || Some(target.as_str()) != path.to_str() {
                    return Err(unsettled(&key).into());
                }
                owned = active_note(&key, &raw, true, true)?;
                old = Some(raw);
                continue;
            }
            let check = |p: &str| points_at(p, entry, &identity).map_err(|_| unsettled(&key));
            let overlaps = check(&key)?
                || (parent != Some(key.as_str())
                    && parent.map(check).transpose()?.unwrap_or(false));
            if let Some(note) = active_note(&key, &raw, false, overlaps)? {
                if note.live == live && parent == Some(key.as_str()) {
                    candidates.push((id, raw, note));
                }
            }
        }
        let (after, mut owned) = alter(&before, entry, owned.as_ref(), remove)?;
        let next = stamp(&after)?;
        let revisions = refresh(&mut owned, &next, candidates)?;
        owned.state = if remove {
            State::Removing
        } else {
            State::Adding
        };
        let proof = hex::encode(Sha256::digest(serde_json::to_vec(&(
            &i.installation_id,
            i.generation,
            path,
            remove,
            &live,
            &next,
            &old,
            &revisions,
            &context,
            revision,
        ))?));
        Ok(Change {
            before,
            after,
            owned,
            old,
            revisions,
            context,
            proof,
        })
    }

    fn count(changed: usize) -> rusqlite::Result<()> {
        if changed != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    pub(in crate::installer) fn preview(
        state: &dyn InstallerHost,
        i: &Installation,
        path: &Path,
        remove: bool,
    ) -> AppResult<(String, String, String)> {
        let lease = lock(state)?;
        reconcile_locked(state)?;
        let (entry, _pins) = eligibility(state, i, path, remove)?;
        let p = plan(state, i, path, &entry, remove, &lease.revision()?)?;
        let operation = if remove {
            "只移除本安装创建的用户 PATH 条目"
        } else {
            "追加到用户 PATH 末尾，系统及已有条目仍优先"
        };
        Ok((
            entry,
            format!(
                "{operation}。不修改系统 PATH。现有终端不会自动刷新；请新开终端，必要时重新登录。"
            ),
            p.proof,
        ))
    }

    pub(in crate::installer) fn apply(
        state: &dyn InstallerHost,
        i: &Installation,
        path: &Path,
        remove: bool,
        proof: &str,
    ) -> AppResult<()> {
        let lease = lock(state)?;
        let (entry, _pins) = eligibility(state, i, path, remove)?;
        let change = plan(state, i, path, &entry, remove, &lease.revision()?)?;
        if change.proof != proof {
            return Err(STALE.into());
        }
        lease.invalidate()?;
        let path_string = path.to_str().ok_or(CONFLICT)?;
        #[derive(Serialize)]
        struct Envelope<'a> {
            #[serde(flatten)]
            owned: &'a Owned,
            journal: Journal,
        }
        let pending = serde_json::to_string(&Envelope {
            owned: &change.owned,
            journal: Journal {
                before: stamp(&change.before)?,
                prior: change.old.clone(),
                peers: change.revisions.clone(),
            },
        })?;
        {
            let db = state.db()?;
            db.durable(||{
                if let Some(old)=&change.old {
                    count(db.exec_write("UPDATE cli_paths SET proof=?3 WHERE installation_id=?1 AND proof=?2",params![i.installation_id,old,pending])?)
                }else{
                    count(db.exec_write("INSERT INTO cli_paths(installation_id,entry,target,proof) VALUES(?1,?2,?3,?4)",params![i.installation_id,entry,path_string,pending])?)
                }
            })?;
        }
        let reg = Registry {
            path,
            remove,
            context: &change.context,
        };
        match commit(&reg, &change.before, &change.after) {
            Ok(()) => (),
            Err(CommitError::Uncertain(e)) => {
                return Err(format!("PATH 变更未核实，原确认不可重放：{e}").into())
            }
            Err(CommitError::Unchanged(e)) => {
                let db = state.db()?;
                db.durable(|| {
                    if let Some(old) = &change.old {
                        count(db.exec_write(
                            "UPDATE cli_paths SET proof=?3 WHERE installation_id=?1 AND proof=?2",
                            params![i.installation_id, pending, old],
                        )?)
                    } else {
                        count(db.exec_write(
                            "DELETE FROM cli_paths WHERE installation_id=?1 AND proof=?2",
                            params![i.installation_id, pending],
                        )?)
                    }
                })
                .map_err(|_| "未修改 PATH，但确认记录待核对")?;
                return Err(e);
            }
        }
        let mut active = change.owned;
        active.state = State::Active;
        let active = serde_json::to_string(&active)?;
        let saved = (|| -> AppResult<()> {
            let db = state.db()?;
            db.durable(|| {
                if remove {
                    count(db.exec_write(
                        "DELETE FROM cli_paths WHERE installation_id=?1 AND proof=?2",
                        params![i.installation_id, pending],
                    )?)?;
                } else {
                    count(db.exec_write(
                        "UPDATE cli_paths SET proof=?3 WHERE installation_id=?1 AND proof=?2",
                        params![i.installation_id, pending, active],
                    )?)?;
                }
                for (id, old, new) in change.revisions {
                    count(db.exec_write(
                        "UPDATE cli_paths SET proof=?3 WHERE installation_id=?1 AND proof=?2",
                        params![id, old, new],
                    )?)?;
                }
                Ok(())
            })?;
            Ok(())
        })();
        saved.map_err(|e| format!("用户 PATH 已变更，记录待核对：{e}").into())
    }
}

#[cfg(windows)]
pub(super) use native::{apply, installation_command_dir, preview, reconcile};
