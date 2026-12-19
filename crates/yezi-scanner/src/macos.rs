//! macOS 应用包发现：`/Applications` 与 `~/Applications` 下 `*.app/Contents/Info.plist`。
//! XML 和二进制 plist 使用同一有界解析器。

/// `Info.plist` 中与匹配相关的字段。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
pub struct MacBundleMeta {
    #[serde(rename = "CFBundleDisplayName")]
    pub display_name: Option<String>,
    #[serde(rename = "CFBundleName")]
    pub name: Option<String>,
    #[serde(rename = "CFBundleIdentifier")]
    pub identifier: Option<String>,
    #[serde(rename = "CFBundleShortVersionString")]
    pub short_version: Option<String>,
    #[serde(rename = "CFBundleVersion")]
    pub version: Option<String>,
    #[serde(rename = "CFBundleExecutable")]
    pub executable: Option<String>,
}

impl MacBundleMeta {
    /// 展示名：`CFBundleDisplayName` 优先，其次 `CFBundleName`。
    pub fn title(&self) -> Option<&str> {
        self.display_name.as_deref().or(self.name.as_deref())
    }

    /// 版本：`CFBundleShortVersionString` 优先，其次 `CFBundleVersion`。
    pub fn version_string(&self) -> Option<&str> {
        self.short_version.as_deref().or(self.version.as_deref())
    }
}

const MAX_INFO: usize = 8 * 1024 * 1024;

/// Parse only the top-level dictionary; serde's named fields reject duplicates.
pub fn parse_info_plist(bytes: &[u8]) -> Option<MacBundleMeta> {
    if bytes.len() > MAX_INFO {
        return None;
    }
    let meta: MacBundleMeta = if bytes.starts_with(b"bplist00") {
        plist::from_bytes(bytes).ok()?
    } else {
        plist::from_reader_xml(bytes).ok()?
    };
    if meta == MacBundleMeta::default() {
        None
    } else {
        Some(meta)
    }
}

pub fn parse_info_plist_xml(xml: &str) -> Option<MacBundleMeta> {
    parse_info_plist(xml.as_bytes())
}

pub fn verified_main_name(meta: &MacBundleMeta) -> Option<&str> {
    let s = meta.executable.as_deref()?;
    (!s.is_empty()
        && s.len() <= 255
        && s.trim() == s
        && !s.starts_with('.')
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control))
    .then_some(s)
}

/// The scanner displays the entry as a hint, but imports the bundle itself.
pub fn checked_bundle_program(
    root: &std::path::Path,
    meta: &MacBundleMeta,
) -> Option<std::path::PathBuf> {
    if !root.extension()?.eq_ignore_ascii_case("app") || !root.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let contents = root.join("Contents");
    let macos = contents.join("MacOS");
    if !contents.symlink_metadata().ok()?.is_dir() || !macos.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let program = macos.join(verified_main_name(meta)?);
    program
        .symlink_metadata()
        .ok()?
        .is_file()
        .then_some(program)
}

/// Reconcile a scanner-provided main entry only when it matches the manifest's
/// declared entry exactly. Reading a valid path does not authorize removal.
pub fn verified_scanned_bundle(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let root = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        path
    } else {
        path.parent()?.parent()?.parent()?
    };
    // Nested apps are helpers of another product, not top-level candidates.
    if root.ancestors().skip(1).any(|part| {
        part.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    }) {
        return None;
    }
    let meta = read_info_plist(&root.join("Contents/Info.plist"))?;
    let main = checked_bundle_program(root, &meta)?;
    (path == root || path == main).then(|| root.to_path_buf())
}
#[cfg(target_os = "macos")]
impl super::AppScanner {
    /// 扫描 `/Applications` 与 `~/Applications` 下一层 `*.app`。
    pub(crate) fn scan_macos_apps() -> Vec<super::ScannedRawApp> {
        use std::path::PathBuf;
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Ok(home) = std::env::var("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
        scan_applications(&roots)
    }
}

#[doc(hidden)]
pub fn scan_applications(roots: &[std::path::PathBuf]) -> Vec<super::ScannedRawApp> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(entries) = crate::scan_io::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let bundle = entry.path();
            if !crate::scan_io::plain_dir(&bundle)
                || !crate::scan_io::plain_dir(&bundle.join("Contents"))
                || !bundle
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            {
                continue;
            }
            let Some(meta) = read_info_plist(&bundle.join("Contents").join("Info.plist")) else {
                continue;
            };
            let bundle_str = bundle.to_string_lossy().to_string();
            let title = meta.title().map(str::to_string).unwrap_or_else(|| {
                bundle
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            });
            let Some(binary) = checked_bundle_program(&bundle, &meta) else {
                continue;
            };
            out.push(super::ScannedRawApp {
                display_name: title,
                display_version: meta.version_string().unwrap_or("").to_string(),
                install_location: Some(bundle_str.clone()),
                display_icon: Some(binary.to_string_lossy().into_owned()),
                installed_at: super::AppScanner::detect_path_installed_at(&bundle_str),
                registry_key: meta.identifier.clone(),
                source_kind: Some(super::types::SourceKind::MacosApp),
                ..Default::default()
            });
        }
    }
    out
}

/// Only read a bounded regular Info.plist; never run a helper program.
pub fn read_info_plist(path: &std::path::Path) -> Option<MacBundleMeta> {
    use std::io::Read;
    let m = path.symlink_metadata().ok()?;
    if !m.is_file() || m.len() > MAX_INFO as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_INFO as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    parse_info_plist(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VSCODE_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>English</string>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeName</key>
			<string>Bash script</string>
		</dict>
	</array>
	<key>CFBundleDisplayName</key>
	<string>Code</string>
	<key>CFBundleExecutable</key>
	<string>Electron</string>
	<key>CFBundleIdentifier</key>
	<string>com.microsoft.VSCode</string>
	<key>CFBundleName</key>
	<string>Visual Studio Code</string>
	<key>CFBundleShortVersionString</key>
	<string>1.92.0</string>
	<key>CFBundleVersion</key>
	<string>1.92.0</string>
	<key>LSMinimumSystemVersion</key>
	<string>10.15</string>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>"#;

    #[test]
    fn binary_and_xml_describe_the_same_root_and_program() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Example.app");
        let body = app.join("Contents");
        std::fs::create_dir_all(body.join("MacOS")).unwrap();
        let program = body.join("MacOS").join("Electron");
        std::fs::write(&program, b"never executed").unwrap();
        let value = plist::Value::from_reader_xml(VSCODE_PLIST.as_bytes()).unwrap();
        let mut bin = Vec::new();
        value.to_writer_binary(&mut bin).unwrap();
        for bytes in [VSCODE_PLIST.as_bytes(), bin.as_slice()] {
            std::fs::write(body.join("Info.plist"), bytes).unwrap();
            let meta = read_info_plist(&body.join("Info.plist")).unwrap();
            assert_eq!(meta.version_string(), Some("1.92.0"));
            assert_eq!(checked_bundle_program(&app, &meta), Some(program.clone()));
            assert_eq!(verified_scanned_bundle(&program), Some(app.clone()));
            assert_eq!(verified_scanned_bundle(&app), Some(app.clone()));
        }
    }

    #[test]
    fn parses_core_bundle_fields() {
        let meta = parse_info_plist_xml(VSCODE_PLIST).expect("parsed");
        assert_eq!(meta.display_name.as_deref(), Some("Code"));
        assert_eq!(meta.name.as_deref(), Some("Visual Studio Code"));
        assert_eq!(meta.identifier.as_deref(), Some("com.microsoft.VSCode"));
        assert_eq!(meta.short_version.as_deref(), Some("1.92.0"));
        assert_eq!(meta.executable.as_deref(), Some("Electron"));
        assert_eq!(meta.title(), Some("Code"));
        assert_eq!(meta.version_string(), Some("1.92.0"));
    }

    #[test]
    fn nested_dict_keys_do_not_override_top_level_and_entities_unescape() {
        let xml = r#"<plist><dict>
            <key>CFBundleName</key><string>Tom &amp; Jerry</string>
            <key>CFBundleVersion</key><string>42</string>
        </dict></plist>"#;
        let meta = parse_info_plist_xml(xml).unwrap();
        assert_eq!(meta.title(), Some("Tom & Jerry"));
        assert_eq!(meta.version_string(), Some("42"));
        assert!(parse_info_plist_xml("<plist><dict></dict></plist>").is_none());
        assert!(parse_info_plist_xml("<key>CFBundleName").is_none());
    }
}
