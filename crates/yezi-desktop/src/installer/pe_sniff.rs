use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// PE 安装程序签名类别（纯字节嗅探，不执行目标二进制）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerSignature {
    Nsis,
    Inno,
    WixBurn,
    SquirrelVelopack,
    InstallShield,
    Sfx,
    VersionInfoInstaller,
    None,
}

/// PE Optional Header `Subsystem` 字段分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeSubsystem {
    Gui,
    Cui,
    Other(u16),
    Unknown,
}

/// `.exe` 二进制静态嗅探结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExeInspection {
    pub signature: InstallerSignature,
    pub subsystem: PeSubsystem,
    pub is_pe: bool,
}

impl ExeInspection {
    pub fn has_installer_signature(self) -> bool {
        self.signature != InstallerSignature::None
    }
}

fn bytes_contain(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn bytes_contain_ascii_insensitive(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack.windows(needle_lower.len()).any(|w| {
        w.iter()
            .zip(needle_lower.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

fn bytes_contain_utf16le_ascii_insensitive(haystack: &[u8], ascii_lower: &[u8]) -> bool {
    let needle_len = ascii_lower.len().saturating_mul(2);
    if needle_len == 0 || haystack.len() < needle_len {
        return false;
    }
    haystack.windows(needle_len).any(|w| {
        ascii_lower
            .iter()
            .enumerate()
            .all(|(idx, &b)| w[idx * 2].to_ascii_lowercase() == b && w[idx * 2 + 1] == 0)
    })
}

fn find_ascii_or_utf16_positions(haystack: &[u8], ascii_lower: &[u8]) -> Vec<usize> {
    let mut positions = Vec::new();
    let len = ascii_lower.len();
    if len > 0 && haystack.len() >= len {
        for (i, w) in haystack.windows(len).enumerate() {
            if w.iter()
                .zip(ascii_lower.iter())
                .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                positions.push(i + len);
            }
        }
    }
    let u16_len = len.saturating_mul(2);
    if u16_len > 0 && haystack.len() >= u16_len {
        for (i, w) in haystack.windows(u16_len).enumerate() {
            if ascii_lower
                .iter()
                .enumerate()
                .all(|(idx, &b)| w[idx * 2].to_ascii_lowercase() == b && w[idx * 2 + 1] == 0)
            {
                positions.push(i + u16_len);
            }
        }
    }
    positions
}

fn has_version_info_installer_hint(bytes: &[u8]) -> bool {
    const KEYS: &[&[u8]] = &[b"filedescription", b"productname", b"internalname"];
    const HINTS: &[&[u8]] = &[b"setup", b"installer"];

    for key in KEYS {
        for end_pos in find_ascii_or_utf16_positions(bytes, key) {
            let window_end = end_pos.saturating_add(160).min(bytes.len());
            let slice = &bytes[end_pos..window_end];
            for hint in HINTS {
                if bytes_contain_ascii_insensitive(slice, hint)
                    || bytes_contain_utf16le_ascii_insensitive(slice, hint)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// 解析 PE 头与 Optional Header `Subsystem` 字段（严格边界校验，任意截断或非 PE 字节永不 panic）。
pub fn parse_pe_subsystem(bytes: &[u8]) -> (bool, PeSubsystem) {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return (false, PeSubsystem::Unknown);
    }
    let e_lfanew =
        u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
    let Some(pe_end) = e_lfanew.checked_add(4) else {
        return (false, PeSubsystem::Unknown);
    };
    if pe_end > bytes.len() || &bytes[e_lfanew..pe_end] != b"PE\0\0" {
        return (false, PeSubsystem::Unknown);
    }

    let opt_offset = match e_lfanew.checked_add(24) {
        Some(v) => v,
        None => return (true, PeSubsystem::Unknown),
    };
    let Some(magic_end) = opt_offset.checked_add(2) else {
        return (true, PeSubsystem::Unknown);
    };
    if magic_end > bytes.len() {
        return (true, PeSubsystem::Unknown);
    }
    let magic = u16::from_le_bytes([bytes[opt_offset], bytes[opt_offset + 1]]);
    if magic != 0x10B && magic != 0x20B {
        return (true, PeSubsystem::Unknown);
    }

    // PE32 (0x10B) 与 PE32+ (0x20B) 的 Subsystem 字段均位于 Optional Header + 68。
    let Some(sub_offset) = opt_offset.checked_add(68) else {
        return (true, PeSubsystem::Unknown);
    };
    let Some(sub_end) = sub_offset.checked_add(2) else {
        return (true, PeSubsystem::Unknown);
    };
    if sub_end > bytes.len() {
        return (true, PeSubsystem::Unknown);
    }
    let raw_sub = u16::from_le_bytes([bytes[sub_offset], bytes[sub_offset + 1]]);
    let subsystem = match raw_sub {
        2 => PeSubsystem::Gui,
        3 => PeSubsystem::Cui,
        other => PeSubsystem::Other(other),
    };
    (true, subsystem)
}

fn sniff_installer_signature(bytes: &[u8]) -> InstallerSignature {
    if bytes_contain(bytes, b"NullsoftInst") {
        return InstallerSignature::Nsis;
    }
    if bytes_contain_ascii_insensitive(bytes, b"inno setup")
        || bytes_contain(bytes, b"InnoSetup")
        || bytes_contain_ascii_insensitive(bytes, b"jr.inno")
    {
        return InstallerSignature::Inno;
    }
    if bytes_contain_ascii_insensitive(bytes, b".wixburn")
        || bytes_contain_ascii_insensitive(bytes, b"wixbundle")
    {
        return InstallerSignature::WixBurn;
    }
    if bytes_contain_ascii_insensitive(bytes, b"squirrelawareversion")
        || bytes_contain_ascii_insensitive(bytes, b"velopack")
    {
        return InstallerSignature::SquirrelVelopack;
    }
    if bytes_contain_ascii_insensitive(bytes, b"installshield") {
        return InstallerSignature::InstallShield;
    }
    if bytes_contain(bytes, b";!@Install@!UTF-8!")
        || bytes_contain_ascii_insensitive(bytes, b"winrar sfx")
    {
        return InstallerSignature::Sfx;
    }
    if has_version_info_installer_hint(bytes) {
        return InstallerSignature::VersionInfoInstaller;
    }
    InstallerSignature::None
}

/// 从内存字节切片嗅探安装器签名与 PE 子系统。
pub fn inspect_exe_bytes(bytes: &[u8]) -> ExeInspection {
    let (is_pe, subsystem) = parse_pe_subsystem(bytes);
    let signature = sniff_installer_signature(bytes);
    ExeInspection {
        signature,
        subsystem,
        is_pe,
    }
}

/// 从磁盘 `.exe` 文件读取头部（最多 512 KiB）及尾部（超过 512 KiB 时补读 64 KiB）做签名与 PE 子系统嗅探。
pub fn inspect_exe_file(path: &Path) -> ExeInspection {
    const HEAD_CAP: usize = 512 * 1024;
    const TAIL_CAP: usize = 64 * 1024;

    let Ok(mut file) = File::open(path) else {
        return ExeInspection {
            signature: InstallerSignature::None,
            subsystem: PeSubsystem::Unknown,
            is_pe: false,
        };
    };

    let mut head = vec![0u8; HEAD_CAP];
    let n = match file.read(&mut head) {
        Ok(0) => {
            return ExeInspection {
                signature: InstallerSignature::None,
                subsystem: PeSubsystem::Unknown,
                is_pe: false,
            };
        }
        Ok(n) => n,
        Err(_) => {
            return ExeInspection {
                signature: InstallerSignature::None,
                subsystem: PeSubsystem::Unknown,
                is_pe: false,
            };
        }
    };
    let mut inspection = inspect_exe_bytes(&head[..n]);

    if inspection.signature == InstallerSignature::None {
        if let Ok(meta) = file.metadata() {
            let file_len = meta.len();
            if file_len > HEAD_CAP as u64 {
                let tail_len = (file_len - HEAD_CAP as u64).min(TAIL_CAP as u64);
                if file.seek(SeekFrom::End(-(tail_len as i64))).is_ok() {
                    let mut tail = vec![0u8; tail_len as usize];
                    if let Ok(m) = file.read(&mut tail) {
                        let tail_sig = sniff_installer_signature(&tail[..m]);
                        if tail_sig != InstallerSignature::None {
                            inspection.signature = tail_sig;
                        }
                    }
                }
            }
        }
    }

    inspection
}

/// Windows SetupExe 安装器类型（兼容 `sniff_setup_kind` 与 `silent_args_for_setup_kind` 调用面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupKind {
    Nsis,
    Inno,
    Unknown,
}

pub fn sniff_setup_kind(bytes: &[u8]) -> SetupKind {
    match inspect_exe_bytes(bytes).signature {
        InstallerSignature::Nsis => SetupKind::Nsis,
        InstallerSignature::Inno => SetupKind::Inno,
        _ => SetupKind::Unknown,
    }
}

pub fn sniff_setup_kind_from_file(path: &Path) -> SetupKind {
    match inspect_exe_file(path).signature {
        InstallerSignature::Nsis => SetupKind::Nsis,
        InstallerSignature::Inno => SetupKind::Inno,
        _ => SetupKind::Unknown,
    }
}

pub fn silent_args_for_setup_kind(kind: &SetupKind) -> Vec<String> {
    match kind {
        SetupKind::Nsis => Vec::new(),
        SetupKind::Inno => Vec::new(),
        SetupKind::Unknown => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造最小合规 PE32 / PE32+ 二进制（包含 DOS header、PE 签名与 Optional Header `Subsystem`）。
    pub(crate) fn build_synthetic_pe(is_pe32_plus: bool, subsystem: u16, extra: &[u8]) -> Vec<u8> {
        let e_lfanew = 0x80usize;
        let opt_offset = e_lfanew + 24;
        let header_end = opt_offset + 96;
        let mut buf = vec![0u8; header_end.max(256) + extra.len()];
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3c..0x40].copy_from_slice(&(e_lfanew as u32).to_le_bytes());
        buf[e_lfanew..e_lfanew + 4].copy_from_slice(b"PE\0\0");
        let magic: u16 = if is_pe32_plus { 0x20B } else { 0x10B };
        buf[opt_offset..opt_offset + 2].copy_from_slice(&magic.to_le_bytes());
        buf[opt_offset + 68..opt_offset + 70].copy_from_slice(&subsystem.to_le_bytes());
        if !extra.is_empty() {
            let start = header_end.max(256);
            buf[start..start + extra.len()].copy_from_slice(extra);
        }
        buf
    }

    #[test]
    fn parses_pe32_and_pe32_plus_subsystems() {
        let cui32 = build_synthetic_pe(false, 3, b"");
        assert_eq!(parse_pe_subsystem(&cui32), (true, PeSubsystem::Cui));

        let gui64 = build_synthetic_pe(true, 2, b"");
        assert_eq!(parse_pe_subsystem(&gui64), (true, PeSubsystem::Gui));

        let other = build_synthetic_pe(true, 1, b"");
        assert_eq!(parse_pe_subsystem(&other), (true, PeSubsystem::Other(1)));
    }

    #[test]
    fn malformed_and_truncated_bytes_never_panic() {
        assert_eq!(parse_pe_subsystem(b""), (false, PeSubsystem::Unknown));
        assert_eq!(parse_pe_subsystem(b"MZ"), (false, PeSubsystem::Unknown));
        assert_eq!(
            parse_pe_subsystem(b"not a pe file at all"),
            (false, PeSubsystem::Unknown)
        );

        let mut bad_offset = vec![0u8; 0x80];
        bad_offset[0..2].copy_from_slice(b"MZ");
        bad_offset[0x3c..0x40].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(
            parse_pe_subsystem(&bad_offset),
            (false, PeSubsystem::Unknown)
        );

        let mut truncated_opt = vec![0u8; 0x80 + 26];
        truncated_opt[0..2].copy_from_slice(b"MZ");
        truncated_opt[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        truncated_opt[0x80..0x84].copy_from_slice(b"PE\0\0");
        truncated_opt[0x80 + 24..0x80 + 26].copy_from_slice(&0x20Bu16.to_le_bytes());
        assert_eq!(
            parse_pe_subsystem(&truncated_opt),
            (true, PeSubsystem::Unknown)
        );
    }

    #[test]
    fn detects_all_installer_signatures() {
        let cases: &[(&[u8], InstallerSignature)] = &[
            (b"prefix NullsoftInst suffix", InstallerSignature::Nsis),
            (b"Inno Setup Setup Data (6.2)", InstallerSignature::Inno),
            (b"jr.Inno.Module", InstallerSignature::Inno),
            (b"section .wixburn data", InstallerSignature::WixBurn),
            (b"WixBundleManifest", InstallerSignature::WixBurn),
            (
                b"SquirrelAwareVersion",
                InstallerSignature::SquirrelVelopack,
            ),
            (
                b"Velopack.Bootstrapper",
                InstallerSignature::SquirrelVelopack,
            ),
            (b"InstallShield Wizard", InstallerSignature::InstallShield),
            (b";!@Install@!UTF-8!\nRunProgram=", InstallerSignature::Sfx),
            (b"WinRAR SFX archive", InstallerSignature::Sfx),
        ];
        for (payload, expected) in cases {
            let pe = build_synthetic_pe(true, 2, payload);
            let res = inspect_exe_bytes(&pe);
            assert!(res.is_pe);
            assert_eq!(res.subsystem, PeSubsystem::Gui);
            assert_eq!(res.signature, *expected);
            assert!(res.has_installer_signature());
        }
    }

    #[test]
    fn detects_utf16le_version_info_installer_hint() {
        let mut utf16_payload = Vec::new();
        for ch in "FileDescription\0My Cool Installer\0".encode_utf16() {
            utf16_payload.extend_from_slice(&ch.to_le_bytes());
        }
        let pe = build_synthetic_pe(true, 2, &utf16_payload);
        let res = inspect_exe_bytes(&pe);
        assert_eq!(res.signature, InstallerSignature::VersionInfoInstaller);

        let clean = build_synthetic_pe(true, 3, b"jbgit cli binary");
        let clean_res = inspect_exe_bytes(&clean);
        assert_eq!(clean_res.signature, InstallerSignature::None);
        assert_eq!(clean_res.subsystem, PeSubsystem::Cui);
        assert!(!clean_res.has_installer_signature());
    }

    #[test]
    fn inspect_exe_file_reads_tail_overlay_when_large() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big-sfx.exe");
        let mut bytes = build_synthetic_pe(true, 2, b"");
        bytes.resize(600 * 1024, 0);
        bytes.extend_from_slice(b";!@Install@!UTF-8!\nTitle=\"BigApp\"");
        std::fs::write(&path, &bytes).unwrap();

        let res = inspect_exe_file(&path);
        assert!(res.is_pe);
        assert_eq!(res.subsystem, PeSubsystem::Gui);
        assert_eq!(res.signature, InstallerSignature::Sfx);
    }
}
