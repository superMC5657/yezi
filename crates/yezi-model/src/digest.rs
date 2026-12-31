//! SHA-256 哈希计算与十六进制校验辅助函数（纯函数，零 IO）。

use sha2::{Digest, Sha256};

/// 计算数据的 SHA-256 哈希并返回小写十六进制字符串。
pub fn sha256_digest_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// A published SHA-256 or certificate fingerprint must be exactly 32 hex-encoded bytes.
pub fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// 校验实际 SHA-256 哈希值与期望哈希值是否匹配（大小写不敏感且去除首尾空白）。
pub fn verify_sha256_str(actual_hex: &str, expected_hex: &str) -> bool {
    let exp = expected_hex.trim();
    let act = actual_hex.trim();
    !exp.is_empty() && !act.is_empty() && act.eq_ignore_ascii_case(exp)
}

/// APK 与其校验清单必须来自同一有效发布仓和 tag。只接受原始 Release 链接，
/// 用 URL 规范化结果排除路径折叠、反斜杠分隔等会改变 HTTP 请求的写法。
pub fn matches_release_url(raw: &str, name: &str, repo: &str, tag: &str) -> bool {
    let Some(path) = raw.strip_prefix("https://github.com/") else {
        return false;
    };
    let Some((owner_repo, rest)) = path.split_once("/releases/download/") else {
        return false;
    };
    let Some((raw_tag, file)) = rest.rsplit_once('/') else {
        return false;
    };
    owner_repo.eq_ignore_ascii_case(repo)
        && !name.contains(['/', '\\'])
        && !rest.contains(['?', '#'])
        && url::Url::parse(raw).is_ok_and(|url| url.path().strip_prefix('/') == Some(path))
        && urlencoding::decode(raw_tag).is_ok_and(|value| value == tag)
        && urlencoding::decode(file).is_ok_and(|value| value == name)
}

/// Both shells compare the same public release generation. An unversioned or
/// unstamped source is insufficient evidence to attach an unsigned receipt.
pub fn source_token(tag: &str, asset: &crate::models::ReleaseAsset) -> Option<String> {
    let id = asset.upstream_id.as_deref()?;
    if tag.is_empty()
        || id.parse::<u64>().ok().filter(|id| *id > 0).is_none()
        || asset.download_url.is_empty()
    {
        return None;
    }
    let identity = serde_json::to_vec(&(
        tag,
        id,
        &asset.name,
        &asset.download_url,
        asset.size_bytes.to_string(),
        asset
            .sha256
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
    ))
    .ok()?;
    Some(sha256_digest_hex(&identity))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_release_url_must_retain_repo_tag_and_filename() {
        let check = |raw| matches_release_url(raw, "A B.apk", "o/r", "v1/arm");
        assert!(check(
            "https://github.com/O/R/releases/download/v1%2Farm/A%20B.apk"
        ));
        assert!(!check(
            "https://github.com/o/r/releases/download/v1%2Farm/A%20B.apk?arg"
        ));
        assert!(!check(
            "https://github.com/o/new/releases/download/v1%2Farm/A%20B.apk"
        ));
        assert!(!check(
            "https://github.com/o/r/releases/download/v1/A%20B.apk"
        ));
        assert!(!matches_release_url(
            "https://github.com/o/r/releases/download/../a.apk",
            "a.apk",
            "o/r",
            ".."
        ));
        assert!(!matches_release_url(
            "https://github.com/o/r/releases/download/v1/sub%2Fa.apk",
            "sub/a.apk",
            "o/r",
            "v1"
        ));
    }

    #[test]
    fn sha256_digest_and_verify_work_case_insensitively() {
        let digest = sha256_digest_hex(b"yezi");
        assert_eq!(digest.len(), 64);
        assert!(is_sha256_hex(&digest.to_uppercase()));
        for invalid in [&digest[..63], &format!("{digest} "), &"x".repeat(64)] {
            assert!(!is_sha256_hex(invalid));
        }
        assert!(verify_sha256_str(
            &digest,
            &format!("  {}  ", digest.to_uppercase())
        ));
        assert!(!verify_sha256_str(&digest, ""));
        assert!(!verify_sha256_str("", &digest));
    }
}
