use super::schema::LicenseGateConfig;

pub use yezi_model::{normalize_license_token, DEFAULT_LICENSE_ALLOWLIST};

/// 编译期校验嵌入配置 `[license_gate]` 段：开启且显式配置 `allowed` 时不可为空。
pub(super) const fn embedded_gate_section_valid(config: &str) -> bool {
    let bytes = config.as_bytes();
    let len = bytes.len();
    let header: &[u8] = b"[license_gate]";
    let hlen = header.len();
    let mut section_start: Option<usize> = None;
    let mut i = 0;
    while i + hlen <= len {
        let mut k = 0;
        while k < hlen && bytes[i + k] == header[k] {
            k += 1;
        }
        if k == hlen {
            section_start = Some(i + hlen);
            break;
        }
        i += 1;
    }
    let start = match section_start {
        Some(s) => s,
        None => return true,
    };
    let mut end = len;
    let mut j = start;
    while j < len {
        if bytes[j] == b'[' && (bytes[j - 1] == b'\n' || bytes[j - 1] == b'\r') {
            end = j;
            break;
        }
        j += 1;
    }
    let mut enabled = true;
    if let Some(pos) = find_bytes(bytes, start, end, b"enabled") {
        let mut p = pos + 7;
        while p < end && bytes[p] != b'=' && bytes[p] != b'\n' {
            p += 1;
        }
        if p < end && bytes[p] == b'=' {
            p += 1;
            while p < end && (bytes[p] == b' ' || bytes[p] == b'\t') {
                p += 1;
            }
            if p + 5 <= end
                && bytes[p] == b'f'
                && bytes[p + 1] == b'a'
                && bytes[p + 2] == b'l'
                && bytes[p + 3] == b's'
                && bytes[p + 4] == b'e'
            {
                enabled = false;
            }
        }
    }
    if !enabled {
        return true;
    }
    let allowed_pos = match find_bytes(bytes, start, end, b"allowed") {
        Some(p) => p,
        None => return true,
    };
    let mut p = allowed_pos + 7;
    while p < end && bytes[p] != b'=' && bytes[p] != b'\n' {
        p += 1;
    }
    if p >= end || bytes[p] != b'=' {
        return true;
    }
    p += 1;
    while p < end && bytes[p] != b'[' && bytes[p] != b'\n' {
        p += 1;
    }
    if p >= end || bytes[p] != b'[' {
        return true;
    }
    p += 1;
    let mut in_quote: Option<u8> = None;
    let mut has_content = false;
    let mut found = false;
    while p < end {
        let b = bytes[p];
        match in_quote {
            None => {
                if b == b']' {
                    break;
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                    has_content = false;
                }
            }
            Some(q) => {
                if b == b'\\' {
                    if p + 1 < end {
                        has_content = true;
                        p += 1;
                    }
                } else if b == q {
                    if has_content {
                        found = true;
                    }
                    in_quote = None;
                } else if b != b' ' && b != b'\t' && b != b'\r' && b != b'\n' {
                    has_content = true;
                }
            }
        }
        p += 1;
    }
    found
}

/// 字节子串定位（供上方 `const` 扫描使用）。
const fn find_bytes(hay: &[u8], start: usize, end: usize, needle: &[u8]) -> Option<usize> {
    let nlen = needle.len();
    if nlen == 0 {
        return Some(start);
    }
    let mut i = start;
    while i + nlen <= end {
        let mut k = 0;
        while k < nlen && hay[i + k] == needle[k] {
            k += 1;
        }
        if k == nlen {
            return Some(i);
        }
        i += 1;
    }
    None
}

const _: () = assert!(
    embedded_gate_section_valid(super::EMBEDDED_CONFIG),
    "license_gate.allowed 为空/非法，请填写投稿许可名单或显式 enabled=false"
);

/// 嵌入门禁运行时复核：`enabled=true` 且 `allowed` 为空或归一后无有效条目时
/// 返回固定文案错误，由 `ProjectConfig::default` 直接 panic，不回退基线。
pub(super) fn validate_embedded_license_gate(gate: &LicenseGateConfig) -> Result<(), String> {
    if !gate.enabled {
        return Ok(());
    }
    let has_valid = gate
        .allowed
        .iter()
        .any(|a| !normalize_license_token(a).is_empty());
    if has_valid {
        Ok(())
    } else {
        Err("license_gate.allowed 为空/非法，请填写投稿许可名单或显式 enabled=false".to_string())
    }
}
