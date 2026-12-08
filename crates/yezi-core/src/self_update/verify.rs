use super::{PendingClientUpdate, SelfUpdateError};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

static TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// 客户端更新下载进度快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientUpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// 返回自更新包缓存目录（`<data_dir>/cache/self-update`）。
pub fn self_update_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("self-update")
}

/// 将 Tauri / config.toml 中的 base64 公钥文本解码为 [`minisign_verify::PublicKey`]。
pub fn decode_public_key(pubkey_b64: &str) -> Result<PublicKey, SelfUpdateError> {
    let text = decode_base64_utf8(pubkey_b64, "minisign 公钥")?;
    PublicKey::decode(text.trim())
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("解析 minisign 公钥失败: {e}")))
}

/// 将 `.sig` / 清单中的 base64 签名文本解码为 [`minisign_verify::Signature`]。
pub fn decode_signature(signature_b64: &str) -> Result<Signature, SelfUpdateError> {
    let text = decode_base64_utf8(signature_b64, "minisign 签名")?;
    Signature::decode(text.trim())
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("解析 minisign 签名失败: {e}")))
}

fn decode_base64_utf8(raw: &str, label: &str) -> Result<String, SelfUpdateError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SelfUpdateError::SignatureInvalid(format!("{label}为空")));
    }
    let bytes = BASE64_STANDARD
        .decode(trimmed)
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("{label} base64 解码失败: {e}")))?;
    String::from_utf8(bytes)
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("{label}非合法 UTF-8 文本: {e}")))
}

/// 验证内存字节载荷与 base64 minisign 公钥/签名是否匹配。
pub fn verify_bytes(
    payload: &[u8],
    pubkey_b64: &str,
    signature_b64: &str,
) -> Result<(), SelfUpdateError> {
    let pk = decode_public_key(pubkey_b64)?;
    let sig = decode_signature(signature_b64)?;
    pk.verify(payload, &sig, true)
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("minisign 验签失败: {e}")))
}

/// 验证磁盘文件与 base64 minisign 公钥/签名是否匹配（优先流式 Blake2b，兼容旧版非预哈希签名）。
pub fn verify_file(
    path: &Path,
    pubkey_b64: &str,
    signature_b64: &str,
) -> Result<(), SelfUpdateError> {
    let pk = decode_public_key(pubkey_b64)?;
    let sig = decode_signature(signature_b64)?;

    match pk.verify_stream(&sig) {
        Ok(mut verifier) => {
            let file = std::fs::File::open(path)?;
            let mut reader = BufReader::with_capacity(64 * 1024, file);
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                verifier.update(&buf[..n]);
            }
            verifier
                .finalize()
                .map_err(|e| SelfUpdateError::SignatureInvalid(format!("minisign 验签失败: {e}")))
        }
        Err(minisign_verify::Error::UnsupportedLegacyMode) => {
            let data = std::fs::read(path)?;
            pk.verify(&data, &sig, true)
                .map_err(|e| SelfUpdateError::SignatureInvalid(format!("minisign 验签失败: {e}")))
        }
        Err(e) => Err(SelfUpdateError::SignatureInvalid(format!(
            "minisign 验签失败: {e}"
        ))),
    }
}

/// 在阻塞线程池中执行磁盘文件验签，避免阻塞异步运行时。
pub async fn verify_file_async(
    path: &Path,
    pubkey_b64: &str,
    signature_b64: &str,
) -> Result<(), SelfUpdateError> {
    let path_owned = path.to_path_buf();
    let pk_owned = pubkey_b64.to_string();
    let sig_owned = signature_b64.to_string();
    tokio::task::spawn_blocking(move || verify_file(&path_owned, &pk_owned, &sig_owned))
        .await
        .map_err(|e| SelfUpdateError::SignatureInvalid(format!("验签任务异常: {e}")))?
}

/// 使用当前编译配置中的 `[updater].pubkey` 流式下载并验证更新包。
pub async fn download_and_verify<F>(
    update: &PendingClientUpdate,
    data_dir: &Path,
    cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    on_progress: F,
) -> Result<PathBuf, SelfUpdateError>
where
    F: FnMut(ClientUpdateProgress) + Send,
{
    let pubkey = crate::config::get_project_config().updater.pubkey.as_str();
    download_and_verify_with_pubkey(update, data_dir, pubkey, cancel_rx, on_progress).await
}

/// 使用指定 base64 minisign 公钥流式下载更新包至 `<data_dir>/cache/self-update/` 并验签；
/// 验签失败、取消或传输失败时清理临时文件，不留未验签产物。
pub async fn download_and_verify_with_pubkey<F>(
    update: &PendingClientUpdate,
    data_dir: &Path,
    pubkey_b64: &str,
    mut cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<PathBuf, SelfUpdateError>
where
    F: FnMut(ClientUpdateProgress) + Send,
{
    // 先验证公钥格式，避免无效配置白跑网络下载。
    let _ = decode_public_key(pubkey_b64)?;
    let _ = decode_signature(&update.signature)?;

    if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        return Err(SelfUpdateError::Cancelled);
    }

    let cache_dir = self_update_cache_dir(data_dir);
    tokio::fs::create_dir_all(&cache_dir).await?;

    let file_name = sanitize_asset_filename(update.asset_name.as_deref(), &update.url);
    let nonce = TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cache_dir.join(format!("{file_name}.tmp.{}.{}", std::process::id(), nonce));
    let final_path = cache_dir.join(&file_name);

    let mut tmp_guard = TempFileGuard::new(tmp_path.clone());

    let client = self_update_download_client(&update.url)?;
    let resp = tokio::select! {
        biased;
        _ = crate::installer::downloader_progress::wait_cancelled(cancel_rx.as_mut()) => {
            return Err(SelfUpdateError::Cancelled);
        }
        res = client.get(&update.url).send() => {
            res.map_err(|e| {
                crate::proxy::note_transport_error(&e);
                SelfUpdateError::Download(format!(
                    "请求 {} 失败: {}",
                    crate::log_support::sanitize_url(&update.url),
                    crate::log_support::short_reason(&e.to_string())
                ))
            })?
        }
    };

    if !resp.status().is_success() {
        return Err(SelfUpdateError::Download(format!(
            "{} 返回状态码 {}",
            crate::log_support::sanitize_url(&update.url),
            resp.status()
        )));
    }

    let total = resp.content_length().or(update.size);
    on_progress(ClientUpdateProgress {
        downloaded: 0,
        total,
    });

    let chunk_secs = crate::config::get_project_config()
        .network
        .chunk_timeout_seconds;
    let chunk_timeout = Duration::from_secs(if chunk_secs > 0 { chunk_secs } else { 30 });

    let mut file = tokio::fs::File::create(&tmp_path).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;

    loop {
        let next_chunk = tokio::select! {
            biased;
            _ = crate::installer::downloader_progress::wait_cancelled(cancel_rx.as_mut()) => {
                drop(file);
                return Err(SelfUpdateError::Cancelled);
            }
            res = tokio::time::timeout(chunk_timeout, stream.next()) => {
                match res {
                    Ok(Some(Ok(bytes))) => Some(bytes),
                    Ok(Some(Err(err))) => {
                        drop(file);
                        return Err(SelfUpdateError::Download(format!("读取数据流失败: {err}")));
                    }
                    Ok(None) => None,
                    Err(_) => {
                        drop(file);
                        return Err(SelfUpdateError::Download("下载分片空闲超时".to_string()));
                    }
                }
            }
        };

        let Some(chunk) = next_chunk else {
            break;
        };
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;
        on_progress(ClientUpdateProgress { downloaded, total });
    }

    file.flush().await?;
    drop(file);

    verify_file_async(&tmp_path, pubkey_b64, &update.signature).await?;

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&tmp_path, &final_path).await?;
    tmp_guard.disarm();

    let mut ev = crate::z_log::WideEvent::new("self_update", "verified");
    ev.field("version", &update.version)
        .field("platform", &update.platform_key)
        .field("bytes", downloaded);
    ev.info();

    Ok(final_path)
}

/// 自更新下载的 per-client `no_proxy` 豁免：下载地址指向运行期加速镜像 host 时直连，
/// 与安装包下载通道的镜像直连口径一致；官方地址继承系统代理。
pub(crate) fn self_update_bypass_hosts(url: &str) -> Vec<String> {
    let mirror_host = crate::proxy::default_mirror_host();
    crate::proxy::proxy_hosts_for(url)
        .into_iter()
        .filter(|h| h.eq_ignore_ascii_case(&mirror_host))
        .collect()
}

/// 按代理签名（含镜像 `no_proxy` 豁免）池化复用的自更新下载 Client；系统代理变化即换键重建。
fn self_update_download_client(url: &str) -> Result<reqwest::Client, SelfUpdateError> {
    static SLOT: crate::proxy::ClientSlot = crate::proxy::ClientSlot::new();
    let snap = crate::proxy::current_proxy_snapshot();
    let extra = self_update_bypass_hosts(url);
    SLOT.get_or_build(&snap.signature(&extra), || {
        build_self_update_download_client(&snap, &extra)
    })
    .map_err(|e| SelfUpdateError::Download(format!("构建下载客户端失败: {e}")))
}

fn build_self_update_download_client(
    snap: &crate::proxy::ProxySnapshot,
    extra: &[String],
) -> Result<reqwest::Client, String> {
    let net_conf = &crate::config::get_project_config().network;
    let connect_secs = if net_conf.connect_timeout_seconds > 0 {
        net_conf.connect_timeout_seconds
    } else {
        15
    };
    let builder = reqwest::Client::builder()
        .user_agent(crate::forge::http::USER_AGENT_VALUE)
        .connect_timeout(Duration::from_secs(connect_secs))
        .tcp_keepalive(Duration::from_secs(15));
    crate::proxy::apply_proxy_snapshot(builder, snap, extra)
        .build()
        .map_err(|e| e.to_string())
}

fn sanitize_asset_filename(asset_name: Option<&str>, url: &str) -> String {
    let raw_candidate = asset_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            reqwest::Url::parse(url.trim()).ok().and_then(|u| {
                u.path_segments()
                    .and_then(|mut segs| segs.rfind(|s| !s.is_empty()).map(str::to_string))
            })
        })
        .unwrap_or_else(|| "yezi-update.bin".to_string());

    let base = Path::new(&raw_candidate)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("yezi-update.bin");

    let clean: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();

    if clean.is_empty() || clean == "." || clean == ".." {
        "yezi-update.bin".to_string()
    } else {
        clean
    }
}

/// 临时文件 RAII 守卫：未转正前任何提前返回/错误/取消均尽力删除 `.tmp` 文件。
struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}
