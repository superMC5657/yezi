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

// Inno Setup publishes the loader identification in Shared.Struct.pas and
// finds it by resource type and ID in SetupLdr.dpr, not by a string search.
// https://github.com/jrsoftware/issrc/blob/is-6_5_4/Projects/Src/Shared.Struct.pas
// https://github.com/jrsoftware/issrc/blob/is-6_5_4/Projects/SetupLdr.dpr
// A type and a well-formed record identify the format only, not its publisher
// or whether it is safe to run.
const INNO_RESOURCE_ID: u16 = 11111;
const INNO_TABLE_ID: &[u8; 12] = b"rDlPtS\xcd\xe6\xd7\x7b\x0b\x2a";
const INNO_TABLE_SIZE: usize = 64;

#[derive(Clone, Copy)]
struct ResourceExtent {
    rva: u32,
    offset: u64,
    size: usize,
}

fn inno_resource_extent(header: &[u8]) -> Option<ResourceExtent> {
    use object::{
        pe,
        read::pe::{ImageNtHeaders, PeFile},
    };
    fn extent<P: ImageNtHeaders>(file: PeFile<'_, P>) -> Option<ResourceExtent> {
        let entry = file.data_directory(pe::IMAGE_DIRECTORY_ENTRY_RESOURCE)?;
        let (offset, size) = entry.file_range(&file.section_table()).ok()?;
        let (rva, _) = entry.address_range();
        // The section can sit well beyond our small PE header read, but
        // classification never reads the executable payload or any archive.
        (size > 0 && size <= 2 * 1024 * 1024).then_some(ResourceExtent {
            rva,
            offset: u64::from(offset),
            size: size as usize,
        })
    }
    match object::FileKind::parse(header).ok()? {
        object::FileKind::Pe32 => extent(object::read::pe::PeFile32::parse(header).ok()?),
        object::FileKind::Pe64 => extent(object::read::pe::PeFile64::parse(header).ok()?),
        _ => None,
    }
}

fn recognized_inno_resource(bytes: &[u8], extent: ResourceExtent, file_len: u64) -> Option<()> {
    use object::{
        endian::LittleEndian as LE,
        pe,
        read::pe::{ResourceDirectory, ResourceDirectoryTable},
    };
    fn entry_by_id(
        table: ResourceDirectoryTable<'_>,
        id: u16,
    ) -> Option<&pe::ImageResourceDirectoryEntry> {
        let mut matches = table
            .entries
            .iter()
            .filter(|entry| entry.name_or_id.get(LE) == u32::from(id));
        let hit = matches.next()?;
        matches.next().is_none().then_some(hit)
    }
    let resource = ResourceDirectory::new(bytes);
    let rcdata = entry_by_id(resource.root().ok()?, pe::RT_RCDATA)?;
    let named = entry_by_id(rcdata.data(resource).ok()?.table()?, INNO_RESOURCE_ID)?;
    let languages = named.data(resource).ok()?.table()?;
    if languages.entries.is_empty() || languages.entries.len() > 16 {
        return None;
    }
    for language in languages.entries {
        if language.name_or_id.get(LE) > u16::MAX.into() {
            return None;
        }
        let data = language.data(resource).ok()?.data()?;
        if data.size.get(LE) as usize != INNO_TABLE_SIZE {
            return None;
        }
        let start = data.offset_to_data.get(LE).checked_sub(extent.rva)? as usize;
        let record = bytes.get(start..start.checked_add(INNO_TABLE_SIZE)?)?;
        if !valid_inno_table(
            record,
            extent.offset.checked_add(extent.size as u64)?,
            file_len,
        ) {
            return None;
        }
    }
    Some(())
}

fn valid_inno_table(record: &[u8], image_end: u64, file_len: u64) -> bool {
    if record.len() != INNO_TABLE_SIZE || record.get(..12) != Some(INNO_TABLE_ID) {
        return false;
    }
    let word = |off| u32::from_le_bytes(record[off..off + 4].try_into().expect("fixed table"));
    let offset = |off| u64::from_le_bytes(record[off..off + 8].try_into().expect("fixed table"));
    let minimum = offset(16);
    let setup_exe = offset(24);
    let setup_0 = offset(40);
    let setup_1 = offset(48);
    if word(12) != 2
        || word(32) == 0
        || minimum > file_len
        || minimum <= image_end
        || ![setup_exe, setup_0]
            .into_iter()
            .all(|n| (image_end..minimum).contains(&n))
        || (setup_1 != 0 && !(image_end..minimum).contains(&setup_1))
    {
        return false;
    }
    let mut crc = flate2::Crc::new();
    crc.update(&record[..60]);
    crc.sum() == word(60)
}

fn inspect_header(bytes: &[u8]) -> ExeInspection {
    let (is_pe, subsystem) = parse_pe_subsystem(bytes);
    let signature = sniff_installer_signature(bytes);
    ExeInspection {
        signature,
        subsystem,
        is_pe,
    }
}

/// 从内存字节切片嗅探安装器签名与 PE 子系统。
pub fn inspect_exe_bytes(bytes: &[u8]) -> ExeInspection {
    let mut inspection = inspect_header(bytes);
    if inspection.signature == InstallerSignature::None && inspection.subsystem == PeSubsystem::Gui
    {
        if let Some(extent) = inno_resource_extent(bytes) {
            let start = extent.offset as usize;
            if let Some(resource) = start
                .checked_add(extent.size)
                .and_then(|end| bytes.get(start..end))
            {
                if recognized_inno_resource(resource, extent, bytes.len() as u64).is_some() {
                    inspection.signature = InstallerSignature::Inno;
                }
            }
        }
    }
    inspection
}

/// 检查头部、PE 声明的有界资源区和尾部，不加载或运行安装器。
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
    let mut inspection = inspect_header(&head[..n]);
    if inspection.signature == InstallerSignature::None && inspection.subsystem == PeSubsystem::Gui
    {
        if let Some(extent) = inno_resource_extent(&head[..n]) {
            if let Ok(meta) = file.metadata() {
                let total = meta.len();
                if extent
                    .offset
                    .checked_add(extent.size as u64)
                    .is_some_and(|end| end <= total)
                    && file.seek(SeekFrom::Start(extent.offset)).is_ok()
                {
                    let mut resource = vec![0; extent.size];
                    if file.read_exact(&mut resource).is_ok()
                        && recognized_inno_resource(&resource, extent, total).is_some()
                    {
                        inspection.signature = InstallerSignature::Inno;
                    }
                }
            }
        }
    }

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

    // Ordinary minimal PE32+ resource tree: the data directory names the
    // resource section separately from the PE header and overlay.
    fn inno_resource_fixture() -> (Vec<u8>, usize) {
        const RES: usize = 768 * 1024;
        const RVA: u32 = 0x1000;
        fn put(b: &mut [u8], start: usize, val: u32) {
            b[start..start + 4].copy_from_slice(&val.to_le_bytes());
        }
        let mut b = build_synthetic_pe(true, 2, b"");
        b.resize(RES + 4096, 0);
        let pe = 0x80;
        let opt = pe + 24;
        b[pe + 4..pe + 6].copy_from_slice(&0x8664u16.to_le_bytes());
        b[pe + 6..pe + 8].copy_from_slice(&1u16.to_le_bytes());
        b[pe + 20..pe + 22].copy_from_slice(&240u16.to_le_bytes());
        put(&mut b, opt + 108, 16);
        put(&mut b, opt + 128, RVA);
        put(&mut b, opt + 132, 512);
        let section = opt + 240;
        b[section..section + 5].copy_from_slice(b".rsrc");
        put(&mut b, section + 8, 512);
        put(&mut b, section + 12, RVA);
        put(&mut b, section + 16, 512);
        put(&mut b, section + 20, RES as u32);
        for (table, id, target) in [
            (0, 10, 0x8000_0018),
            (24, 11111, 0x8000_0030),
            (48, 0x409, 72),
        ] {
            b[RES + table + 14] = 1;
            put(&mut b, RES + table + 16, id);
            put(&mut b, RES + table + 20, target);
        }
        put(&mut b, RES + 72, RVA + 96);
        put(&mut b, RES + 76, 64);
        let table = &mut b[RES + 96..RES + 160];
        table[..12].copy_from_slice(INNO_TABLE_ID);
        put(table, 12, 2);
        for (at, off) in [(16, RES + 2048), (24, RES + 1024), (40, RES + 1120)] {
            table[at..at + 8].copy_from_slice(&(off as u64).to_le_bytes());
        }
        put(table, 32, 2048);
        let mut crc = flate2::Crc::new();
        crc.update(&table[..60]);
        put(table, 60, crc.sum());
        (b, RES)
    }

    #[test]
    fn recognizes_bounded_inno_resource_beyond_the_pe_header() {
        let (data, _) = inno_resource_fixture();
        assert_eq!(inspect_exe_bytes(&data).signature, InstallerSignature::Inno);
        let output = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(output.path(), &data).unwrap();
        assert_eq!(
            inspect_exe_file(output.path()).signature,
            InstallerSignature::Inno
        );
    }

    #[test]
    fn unrelated_or_incomplete_resources_are_not_inno() {
        let (mut data, resource) = inno_resource_fixture();
        assert_eq!(
            inspect_exe_bytes(&data[..resource + 600]).signature,
            InstallerSignature::None
        );
        // Same ordinary RCDATA value in a different resource ID is not Inno.
        data[resource + 40] = 0;
        assert_eq!(inspect_exe_bytes(&data).signature, InstallerSignature::None);
        let (mut data, resource) = inno_resource_fixture();
        // A short data record in an otherwise intact resource table.
        data[resource + 76] = 32;
        assert_eq!(inspect_exe_bytes(&data).signature, InstallerSignature::None);
        let (mut data, resource) = inno_resource_fixture();
        data[resource + 159] ^= 1;
        assert_eq!(inspect_exe_bytes(&data).signature, InstallerSignature::None);
        let text = build_synthetic_pe(true, 2, INNO_TABLE_ID);
        assert_eq!(inspect_exe_bytes(&text).signature, InstallerSignature::None);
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
