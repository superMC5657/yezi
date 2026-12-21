//! Installer observations, not authorization. Never use a scanner name match,
//! a path or a digest by itself to identify an installed product.
use super::AssetKind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProductIdentity {
    pub product: String,
    pub publisher: String,
    pub component: String,
}

impl ProductIdentity {
    #[cfg(any(windows, target_os = "macos"))]
    fn new(product: &str, publisher: &str, component: &str) -> Option<Self> {
        let field = |s: &str| {
            let s = s.trim();
            (!s.is_empty() && s.len() <= 512).then(|| s.to_lowercase())
        };
        Some(Self {
            product: field(product)?,
            publisher: field(publisher)?,
            component: field(component)?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ExpectedProduct {
    pub product: String,
    pub publisher: String,
    pub msi_code: Option<String>,
    /// Prior product codes enumerated by Windows for the archive's UpgradeCode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub msi_related: Vec<String>,
    /// Exact platform package version (e.g. RPM epoch:version-release).
    #[serde(default)]
    pub native_stamp: Option<String>,
}

impl ExpectedProduct {
    pub(super) fn matches(&self, proof: &ProductIdentity) -> bool {
        self.product == proof.product && self.publisher == proof.publisher
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MsiRegistration {
    pub scope: String,
    pub code: String,
}
impl MsiRegistration {
    pub(super) fn predecessor_of(&self, expected: &ExpectedProduct) -> bool {
        expected.msi_code.as_deref() == Some(&self.code)
            || expected.msi_related.contains(&self.code)
    }
    pub(super) fn confirms(&self, expected: &ExpectedProduct, before: Option<&Self>) -> bool {
        expected.msi_code.as_deref() == Some(&self.code)
            && before.is_none_or(|old| old.scope == self.scope && old.predecessor_of(expected))
    }
}
#[derive(Clone, Debug)]
pub struct ProgramEvidence {
    pub msi_registration: Option<MsiRegistration>,
    /// RPM database instance and transaction observed in the same file-owner query.
    pub rpm_instance: Option<String>,
    pub native_stamp: Option<String>,
    pub identity: ProductIdentity,
    pub version: Option<String>,
}

pub(super) fn installer_product(path: &Path, kind: &AssetKind) -> Option<ExpectedProduct> {
    #[cfg(windows)]
    return win::installer_product(path, kind);
    #[cfg(target_os = "linux")]
    return (*kind == AssetKind::Rpm)
        .then(|| super::platform::linux::rpm_archive_evidence(path))
        .flatten();
    #[cfg(target_os = "macos")]
    return (*kind == AssetKind::Pkg)
        .then(|| super::platform::macos::pkg_archive_evidence(path))
        .flatten();
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (path, kind);
        None
    }
}

pub(super) fn installed_candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
    #[cfg(windows)]
    return win::installed_candidates(expected);
    #[cfg(target_os = "linux")]
    return super::platform::linux::rpm_candidates(expected);
    #[cfg(target_os = "macos")]
    return super::platform::macos::pkg_candidates(expected);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = expected;
        None
    }
}

/// Candidates whose uninstall entry names the app, compared on letters and
/// digits only (e.g. `T3 Code 0.1.17` for `t3code`). Never an identity proof:
/// used only to record an install whose installer already exited successfully.
pub(super) fn located_candidates(name: &str, id: &str) -> Option<Vec<PathBuf>> {
    #[cfg(windows)]
    {
        let mut paths = win::located_candidates(&name_tokens(name, id))?;
        if paths.is_empty() {
            if let Some(found) =
                yezi_scanner::AppScanner::resolve_installed_app_path(name, id, None)
            {
                let path = PathBuf::from(found);
                if path.is_absolute() && path.is_file() {
                    paths.push(path);
                }
            }
        }
        Some(paths)
    }
    #[cfg(target_os = "macos")]
    {
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(home) = super::paths::user_home_dir() {
            roots.push(home.join("Applications"));
        }
        Some(bundles_named(&roots, &name_tokens(name, id)))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (name, id);
        None
    }
}

/// Top-level `.app` bundles (never links) in `roots` whose name matches.
#[cfg(any(target_os = "macos", test))]
fn bundles_named(roots: &[PathBuf], tokens: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if tokens.is_empty() {
        return found;
    }
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_app = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
            if is_app
                && entry.file_type().is_ok_and(|t| t.is_dir())
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| display_name_matches(stem, tokens))
            {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn a_pkg_installed_bundle_is_found_by_name_and_never_as_a_plain_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("T3 Code.app/Contents")).unwrap();
    std::fs::create_dir_all(root.join("Other.app")).unwrap();
    std::fs::write(root.join("t3code.app"), b"not a bundle").unwrap();
    let found = bundles_named(
        std::slice::from_ref(&root),
        &name_tokens("T3 Code", "acme/t3code"),
    );
    assert_eq!(found, [root.join("T3 Code.app")]);
    assert!(bundles_named(&[root], &[]).is_empty());
}

#[cfg(any(windows, target_os = "macos", test))]
fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(any(windows, target_os = "macos", test))]
pub(super) fn name_tokens(name: &str, id: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for raw in [name, id.rsplit('/').next().unwrap_or(id)] {
        let token = alnum_lower(raw);
        if !token.is_empty() && !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    tokens
}

#[cfg(any(windows, target_os = "macos", test))]
pub(super) fn display_name_matches(display: &str, tokens: &[String]) -> bool {
    let compact = alnum_lower(display);
    let first_word = display
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| !w.is_empty())
        .map(alnum_lower);
    tokens.iter().any(|t| {
        if t.chars().count() >= 3 {
            compact.contains(t.as_str())
        } else {
            compact == *t || first_word.as_deref() == Some(t.as_str())
        }
    })
}

#[test]
fn loose_display_names_match_versioned_and_spaced_registry_names() {
    let tokens = name_tokens("T3 Code", "acme/t3code");
    assert_eq!(tokens, ["t3code"]);
    assert!(display_name_matches("T3 Code 0.1.17", &tokens));
    assert!(display_name_matches("t3-code (User)", &tokens));
    assert!(!display_name_matches("T3 Studio", &tokens));
    let short = name_tokens("Go", "golang/go");
    assert_eq!(short, ["go"]);
    assert!(display_name_matches("Go 1.23.0", &short));
    assert!(display_name_matches("Go", &short));
    assert!(!display_name_matches("Google Chrome", &short));
    assert!(!display_name_matches("MongoDB", &short));
}

/// Version resource of an executable, without requiring product metadata.
pub(super) fn file_version(path: &Path) -> Option<String> {
    #[cfg(windows)]
    return yezi_scanner::AppScanner::read_exe_version(path.to_str()?);
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

pub(super) fn program(path: &Path) -> Option<ProgramEvidence> {
    #[cfg(windows)]
    return win::program(path);
    #[cfg(target_os = "linux")]
    return super::platform::linux::rpm_owner_evidence(path);
    #[cfg(target_os = "macos")]
    {
        if let Some(owned) = super::platform::macos::pkg_owner_evidence(path) {
            return Some(owned);
        }
        let parent = path.parent()?.parent()?;
        let meta = yezi_scanner::macos::read_info_plist(&parent.join("Info.plist"))?;
        if path.parent()?.file_name()?.to_str()? != "MacOS"
            || parent.file_name()?.to_str()? != "Contents"
            || path.file_name()?.to_str()? != yezi_scanner::macos::verified_main_name(&meta)?
        {
            return None;
        }
        let id = meta.identifier.as_deref()?;
        // The product namespace is the bundle identifier, not the display name.
        Some(ProgramEvidence {
            msi_registration: None,
            rpm_instance: None,
            native_stamp: None,
            identity: ProductIdentity::new(id, id, meta.executable.as_deref()?)?,
            version: meta.version_string().map(str::to_owned),
        })
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = path;
        None
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use winreg::{enums::*, RegKey};
    use yezi_scanner::AppScanner;

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn version_strings(path: &Path, fields: &[&str]) -> Option<Vec<String>> {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut handle = 0;
        // SAFETY: Windows APIs receive valid null-terminated strings and a sized output buffer.
        let len = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), &mut handle) };
        if len == 0 || len > 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, len, data.as_mut_ptr().cast()) } == 0 {
            return None;
        }
        let query = |key: &str, unit: usize| -> Option<&[u8]> {
            let mut ptr = std::ptr::null_mut();
            let mut len: u32 = 0;
            if unsafe {
                VerQueryValueW(data.as_ptr().cast(), wide(key).as_ptr(), &mut ptr, &mut len)
            } == 0
                || ptr.is_null()
            {
                return None;
            }
            let start = (ptr as usize).checked_sub(data.as_ptr() as usize)?;
            data.get(start..start.checked_add((len as usize).checked_mul(unit)?)?)
        };
        let translations = query(r"\VarFileInfo\Translation", 1)?;
        let mut proven: Option<Vec<String>> = None;
        let (translations, _) = translations.as_chunks::<4>();
        for &[l0, l1, c0, c1] in translations.iter().take(64) {
            let language = u16::from_le_bytes([l0, l1]);
            let codepage = u16::from_le_bytes([c0, c1]);
            let entry = fields
                .iter()
                .map(|field| {
                    let key = format!(r"\StringFileInfo\{language:04x}{codepage:04x}\{field}");
                    let (raw, _) = query(&key, 2)?.as_chunks::<2>();
                    let utf16: Vec<_> = raw
                        .iter()
                        .copied()
                        .map(u16::from_le_bytes)
                        .take_while(|v| *v != 0)
                        .collect();
                    let text = String::from_utf16(&utf16).ok()?;
                    let text = text.trim();
                    (!text.is_empty() && text.len() <= 512).then(|| text.to_lowercase())
                })
                .collect::<Option<Vec<_>>>();
            if let Some(entry) = entry {
                if proven.as_ref().is_some_and(|prior| prior != &entry) {
                    return None;
                }
                proven = Some(entry);
            }
        }
        proven
    }

    pub(super) fn program(path: &Path) -> Option<ProgramEvidence> {
        if let Some(package) = crate::installer::appx_receipt::program(path) {
            return Some(package);
        }
        let fields = version_strings(path, &["ProductName", "CompanyName", "InternalName"])?;
        Some(ProgramEvidence {
            msi_registration: registration(path, &fields[0], &fields[1]),
            rpm_instance: None,
            native_stamp: None,
            identity: ProductIdentity::new(&fields[0], &fields[1], &fields[2])?,
            version: AppScanner::read_exe_version(path.to_str()?),
        })
    }

    // MSI metadata is opened read-only. None of these APIs executes any installer action.
    #[link(name = "msi")]
    extern "system" {
        fn MsiOpenDatabaseW(path: *const u16, mode: *const u16, out: *mut u32) -> u32;
        fn MsiDatabaseOpenViewW(db: u32, query: *const u16, out: *mut u32) -> u32;
        fn MsiViewExecute(view: u32, params: u32) -> u32;
        fn MsiViewFetch(view: u32, out: *mut u32) -> u32;
        fn MsiRecordGetStringW(record: u32, field: u32, out: *mut u16, size: *mut u32) -> u32;
        fn MsiEnumRelatedProductsW(
            upgrade: *const u16,
            reserved: u32,
            index: u32,
            product: *mut u16,
        ) -> u32;
        fn MsiCloseHandle(handle: u32) -> u32;
    }

    struct Handle(u32);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: unique, Windows-issued handle.
                unsafe { MsiCloseHandle(self.0) };
            }
        }
    }

    fn msi_properties(path: &Path) -> Option<ExpectedProduct> {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut db = Handle(0);
        // SAFETY: null is MSIDBOPEN_READONLY. Out parameters are initialized and
        // owned by RAII guards. Queries below are constant and never execute package code.
        if unsafe { MsiOpenDatabaseW(path.as_ptr(), std::ptr::null(), &mut db.0) } != 0 {
            return None;
        }
        let property = |query: &str| -> Option<String> {
            let mut view = Handle(0);
            let mut row = Handle(0);
            let mut value = [0u16; 513];
            let mut len = value.len() as u32;
            if unsafe {
                MsiDatabaseOpenViewW(db.0, wide(query).as_ptr(), &mut view.0) != 0
                    || MsiViewExecute(view.0, 0) != 0
                    || MsiViewFetch(view.0, &mut row.0) != 0
                    || MsiRecordGetStringW(row.0, 1, value.as_mut_ptr(), &mut len) != 0
            } {
                return None;
            }
            let raw = String::from_utf16(value.get(..len as usize)?).ok()?;
            let s = raw.trim();
            (!s.is_empty()).then(|| s.to_lowercase())
        };
        let upgrade = property("SELECT `Value` FROM `Property` WHERE `Property`='UpgradeCode'")
            .and_then(msi_product_code);
        Some(ExpectedProduct {
            msi_related: upgrade.and_then(related_products).unwrap_or_default(),
            native_stamp: None,
            product: property("SELECT `Value` FROM `Property` WHERE `Property`='ProductName'")?,
            publisher: property("SELECT `Value` FROM `Property` WHERE `Property`='Manufacturer'")?,
            msi_code: Some(msi_product_code(property(
                "SELECT `Value` FROM `Property` WHERE `Property`='ProductCode'",
            )?)?),
        })
    }

    fn related_products(upgrade: String) -> Option<Vec<String>> {
        let upgrade = wide(&upgrade);
        let mut related = Vec::new();
        for index in 0..128 {
            let mut code = [0u16; 39];
            // Windows writes a 38-character product GUID and its terminator.
            match unsafe { MsiEnumRelatedProductsW(upgrade.as_ptr(), 0, index, code.as_mut_ptr()) }
            {
                259 => return Some(related), // ERROR_NO_MORE_ITEMS
                0 if code[38] == 0 => related.push(msi_product_code(
                    String::from_utf16(&code[..38]).ok()?.to_ascii_lowercase(),
                )?),
                _ => return None,
            }
        }
        None
    }

    fn msi_product_code(code: String) -> Option<String> {
        let raw = code.as_bytes();
        (raw.len() == 38
            && raw[0] == b'{'
            && raw[37] == b'}'
            && raw[1..37].iter().enumerate().all(|(index, byte)| {
                if [8, 13, 18, 23].contains(&index) {
                    *byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            }))
        .then_some(code)
    }

    pub(super) fn installer_product(path: &Path, kind: &AssetKind) -> Option<ExpectedProduct> {
        match kind {
            AssetKind::Msi => msi_properties(path),
            AssetKind::SetupExe if crate::installer::capabilities::is_windows_app_package(path) => {
                crate::installer::appx_receipt::archive(path)
            }
            AssetKind::SetupExe => {
                let fields = version_strings(path, &["ProductName", "CompanyName"])?;
                Some(ExpectedProduct {
                    native_stamp: None,
                    product: fields[0].clone(),
                    publisher: fields[1].clone(),
                    msi_related: Vec::new(),
                    msi_code: None,
                })
            }
            _ => None,
        }
    }

    pub(super) fn installed_candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
        if crate::installer::appx_receipt::Intent::read(expected).is_some() {
            return crate::installer::appx_receipt::candidates(expected);
        }
        Some(
            registry_rows(expected)?
                .into_iter()
                .map(|(path, _)| path)
                .collect(),
        )
    }
    pub(super) fn located_candidates(tokens: &[String]) -> Option<Vec<PathBuf>> {
        if tokens.is_empty() {
            return None;
        }
        let mut paths = Vec::new();
        for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                if hive == HKEY_CURRENT_USER && view == KEY_WOW64_32KEY {
                    continue;
                }
                let Ok(root) = RegKey::predef(hive).open_subkey_with_options_flags(
                    r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                    REG_OPTION_OPEN_LINK,
                    KEY_READ | view,
                ) else {
                    continue;
                };
                for key in root.enum_keys().flatten() {
                    let Ok(row) = root.open_subkey_with_options_flags(
                        &key,
                        REG_OPTION_OPEN_LINK,
                        KEY_READ | view,
                    ) else {
                        continue;
                    };
                    let read = |name| row.get_value::<String, _>(name).ok();
                    if !read("DisplayName").is_some_and(|v| display_name_matches(&v, tokens)) {
                        continue;
                    }
                    let target = read("DisplayIcon")
                        .and_then(|v| AppScanner::clean_display_icon(&v))
                        .filter(|path| {
                            path.is_file()
                                && path
                                    .extension()
                                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                                && AppScanner::is_valid_app_executable(path, &[])
                        })
                        .or_else(|| read("InstallLocation").map(PathBuf::from))
                        .filter(|p| p.is_absolute());
                    if let Some(target) = target.filter(|t| !paths.contains(t)) {
                        paths.push(target);
                        if paths.len() >= 32 {
                            return Some(paths);
                        }
                    }
                }
            }
        }
        Some(paths)
    }

    fn registration(path: &Path, product: &str, publisher: &str) -> Option<MsiRegistration> {
        let expected = ExpectedProduct {
            product: product.into(),
            publisher: publisher.into(),
            msi_code: None,
            msi_related: vec![],
            native_stamp: None,
        };
        let mut matches = Vec::new();
        for (target, row) in registry_rows(&expected)? {
            let Some(evidence) = row else {
                continue;
            };
            let real = || crate::installer::paths::canonical(&target).ok();
            if (target.is_file() && real()?.as_path() == path)
                || (target.is_dir() && real()?.as_path() == path.parent()?)
            {
                matches.push(evidence);
            }
        }
        let [one]: [MsiRegistration; 1] = matches.try_into().ok()?;
        Some(one)
    }
    fn registry_rows(
        expected: &ExpectedProduct,
    ) -> Option<Vec<(PathBuf, Option<MsiRegistration>)>> {
        let mut paths = Vec::new();
        for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                // HKCU's uninstall subtree is shared between the two views.
                if hive == HKEY_CURRENT_USER && view == KEY_WOW64_32KEY {
                    continue;
                }
                let root = match RegKey::predef(hive).open_subkey_with_options_flags(
                    r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                    REG_OPTION_OPEN_LINK,
                    KEY_READ | view,
                ) {
                    Ok(root) => root,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(_) => return None,
                };
                let plain = |r: &RegKey| matches!(r.get_raw_value("SymbolicLinkValue"),Err(e) if e.kind()==std::io::ErrorKind::NotFound);
                if !plain(&root) {
                    return None;
                }
                for key in root.enum_keys() {
                    let key = key.ok()?;
                    if expected
                        .msi_code
                        .as_ref()
                        .is_some_and(|code| !key.eq_ignore_ascii_case(code))
                    {
                        continue;
                    }
                    let row = root
                        .open_subkey_with_options_flags(&key, REG_OPTION_OPEN_LINK, KEY_READ | view)
                        .ok()?;
                    if !plain(&row) {
                        return None;
                    }
                    let read = |name| row.get_value::<String, _>(name).ok();
                    if !read("DisplayName")
                        .is_some_and(|v| v.trim().to_lowercase() == expected.product)
                        || !read("Publisher")
                            .is_some_and(|v| v.trim().to_lowercase() == expected.publisher)
                        || expected.msi_code.is_some()
                            && row.get_value::<u32, _>("WindowsInstaller").ok() != Some(1)
                    {
                        continue;
                    }
                    let target = read("DisplayIcon")
                        .and_then(|v| AppScanner::clean_display_icon(&v))
                        .filter(|path| {
                            path.is_file()
                                && path
                                    .extension()
                                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                                && AppScanner::is_valid_app_executable(path, &[])
                        })
                        .or_else(|| read("InstallLocation").map(PathBuf::from))?;
                    if !target.is_absolute() {
                        return None;
                    }
                    let msi = (row.get_value::<u32, _>("WindowsInstaller").ok() == Some(1))
                        .then(|| msi_product_code(key.to_ascii_lowercase()))
                        .flatten()
                        .map(|code| MsiRegistration {
                            scope: if hive == HKEY_CURRENT_USER {
                                "user"
                            } else if view == KEY_WOW64_64KEY {
                                "machine64"
                            } else {
                                "machine32"
                            }
                            .into(),
                            code,
                        });
                    paths.push((target, msi));
                    if paths.len() > 128 {
                        return None;
                    }
                }
            }
        }
        Some(paths)
    }
}

#[test]
fn msi_major_upgrade_requires_related_codes_and_the_same_registry_scope() {
    let expected = ExpectedProduct {
        product: "media".into(),
        publisher: "vendor".into(),
        msi_code: Some("new".into()),
        msi_related: vec!["old".into()],
        native_stamp: None,
    };
    let row = |scope: &str, code: &str| MsiRegistration {
        scope: scope.into(),
        code: code.into(),
    };
    let before = row("user", "old");
    let after = row("user", "new");
    assert!(after.confirms(&expected, Some(&before)));
    assert!(after.confirms(&expected, Some(&after)));
    assert!(after.confirms(&expected, None));
    assert!(!row("machine64", "new").confirms(&expected, Some(&before)));
    assert!(!row("machine32", "new").confirms(&expected, Some(&row("machine64", "old"))));
    assert!(!after.confirms(&expected, Some(&row("user", "different"))));
    assert!(!before.confirms(&expected, Some(&before)));
}
