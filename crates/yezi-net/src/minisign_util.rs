//! Minisign 公钥与签名 base64 解码辅助（`config::override_guard` 与 `self_update::verify` 共用）。

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use minisign_verify::{PublicKey, Signature};

fn decode_base64_utf8(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label}为空"));
    }
    let bytes = BASE64_STANDARD
        .decode(trimmed)
        .map_err(|e| format!("{label} base64 解码失败: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{label}非合法 UTF-8 文本: {e}"))
}

/// 将 `config/yezi.toml` 中的 base64 公钥文本（与 Tauri 稳定版 updater 同格式）解码为 [`minisign_verify::PublicKey`]。
pub fn decode_public_key(pubkey_b64: &str) -> Result<PublicKey, String> {
    let text = decode_base64_utf8(pubkey_b64, "minisign 公钥")?;
    PublicKey::decode(text.trim()).map_err(|e| format!("解析 minisign 公钥失败: {e}"))
}

/// 将 `.sig` / 清单中的 base64 签名文本解码为 [`minisign_verify::Signature`]。
pub fn decode_signature(signature_b64: &str) -> Result<Signature, String> {
    let text = decode_base64_utf8(signature_b64, "minisign 签名")?;
    Signature::decode(text.trim()).map_err(|e| format!("解析 minisign 签名失败: {e}"))
}
