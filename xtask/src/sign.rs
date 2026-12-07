use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use clap::Args;
use minisign::{SecretKey, SecretKeyBox};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Args)]
pub struct SignArgs {
    /// File to sign.
    pub file: PathBuf,
    /// Output signature path (defaults to `<file>.sig`).
    #[arg(short, long)]
    pub output: Option<PathBuf>,
}

pub fn run(args: SignArgs) -> Result<()> {
    let raw_key = std::env::var("TAURI_SIGNING_PRIVATE_KEY")
        .context("TAURI_SIGNING_PRIVATE_KEY environment variable is not set")?;
    let password = std::env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").ok();

    let sig_path = sign_file(
        &args.file,
        args.output.as_deref(),
        &raw_key,
        password.as_deref(),
    )?;
    println!("Signed {} -> {}", args.file.display(), sig_path.display());
    Ok(())
}

/// Sign `file_path` with a Tauri-compatible minisign secret key (base64 or raw minisign text)
/// and write a base64-encoded `.sig` file compatible with `yezi_core::self_update::verify_file`.
pub fn sign_file(
    file_path: &Path,
    output_path: Option<&Path>,
    raw_key: &str,
    password: Option<&str>,
) -> Result<PathBuf> {
    if !file_path.is_file() {
        bail!("file to sign does not exist: {}", file_path.display());
    }

    let sk = decode_secret_key(raw_key, password)?;
    let sig_b64 = sign_file_with_key(file_path, &sk)?;

    let out_path = match output_path {
        Some(p) => p.to_path_buf(),
        None => {
            let mut os = file_path.as_os_str().to_os_string();
            os.push(".sig");
            PathBuf::from(os)
        }
    };
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&out_path, sig_b64)
        .with_context(|| format!("write signature file: {}", out_path.display()))?;
    Ok(out_path)
}

pub fn decode_secret_key(raw_key: &str, password: Option<&str>) -> Result<SecretKey> {
    let key_text = resolve_key_text(raw_key)?;
    let sk_box = SecretKeyBox::from_string(&key_text).context("parse minisign SecretKeyBox")?;

    let pw = password.map(str::to_string);
    if pw.as_deref().is_some_and(|p| !p.is_empty()) {
        return SecretKey::from_box(sk_box, pw).context("decrypt minisign secret key");
    }

    // Try unencrypted first; if encrypted, decrypt with empty password (avoiding interactive prompt).
    let sk_box_fallback =
        SecretKeyBox::from_string(&key_text).context("re-parse minisign SecretKeyBox")?;
    match SecretKey::from_unencrypted_box(sk_box) {
        Ok(sk) => Ok(sk),
        Err(_) => SecretKey::from_box(sk_box_fallback, Some(pw.unwrap_or_default()))
            .context("decrypt minisign secret key with empty password"),
    }
}

fn resolve_key_text(raw_key: &str) -> Result<String> {
    let trimmed = raw_key.trim();
    if trimmed.is_empty() {
        bail!("minisign private key is empty");
    }
    if trimmed.starts_with("untrusted comment:") {
        return Ok(trimmed.to_string());
    }
    if let Ok(decoded) = BASE64_STANDARD.decode(trimmed) {
        if let Ok(text) = String::from_utf8(decoded) {
            if text.trim_start().starts_with("untrusted comment:") {
                return Ok(text);
            }
        }
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        let file_text = std::fs::read_to_string(path)
            .with_context(|| format!("read secret key file: {}", path.display()))?;
        return resolve_key_text(&file_text);
    }
    bail!("TAURI_SIGNING_PRIVATE_KEY is neither base64 minisign key text nor an existing key file");
}

pub fn sign_file_with_key(file_path: &Path, sk: &SecretKey) -> Result<String> {
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("yezi-artifact");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let trusted_comment = format!("timestamp:{now}\tfile:{file_name}");

    let file = std::fs::File::open(file_path)
        .with_context(|| format!("open file for signing: {}", file_path.display()))?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    let sig_box = minisign::sign(
        None,
        sk,
        reader,
        Some(&trusted_comment),
        Some("untrusted comment: signature from yezi secret key"),
    )
    .context("compute minisign signature")?;

    let sig_text = sig_box.into_string();
    Ok(BASE64_STANDARD.encode(sig_text.as_bytes()))
}
