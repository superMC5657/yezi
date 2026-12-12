//! SHA-256 哈希计算与十六进制校验辅助函数（纯函数，零 IO）。

use sha2::{Digest, Sha256};

/// 计算数据的 SHA-256 哈希并返回小写十六进制字符串。
pub fn sha256_digest_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// 校验实际 SHA-256 哈希值与期望哈希值是否匹配（大小写不敏感且去除首尾空白）。
pub fn verify_sha256_str(actual_hex: &str, expected_hex: &str) -> bool {
    let exp = expected_hex.trim();
    let act = actual_hex.trim();
    !exp.is_empty() && !act.is_empty() && act.eq_ignore_ascii_case(exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_digest_and_verify_work_case_insensitively() {
        let digest = sha256_digest_hex(b"yezi");
        assert_eq!(digest.len(), 64);
        assert!(verify_sha256_str(
            &digest,
            &format!("  {}  ", digest.to_uppercase())
        ));
        assert!(!verify_sha256_str(&digest, ""));
        assert!(!verify_sha256_str("", &digest));
    }
}
