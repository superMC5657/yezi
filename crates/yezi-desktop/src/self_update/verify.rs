use super::{PendingClientUpdate, SelfUpdateError};
use crate::installer::downloader_http::TempFileGuard;
use futures_util::StreamExt;
use minisign_verify::{PublicKey, Signature};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// 客户端更新下载进度快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ClientUpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// 返回自更新包缓存目录（`<data_dir>/cache/self-update`）。
pub fn self_update_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("self-update")
}

/// 将 `config/yezi.toml` 中的 base64 公钥文本（与 Tauri 稳定版 updater 同格式）解码为 [`minisign_verify::PublicKey`]。
pub fn decode_public_key(pubkey_b64: &str) -> Result<PublicKey, SelfUpdateError> {
    yezi_net::minisign_util::decode_public_key(pubkey_b64)
        .map_err(SelfUpdateError::SignatureInvalid)
}

/// 将 `.sig` / 清单中的 base64 签名文本解码为 [`minisign_verify::Signature`]。
pub fn decode_signature(signature_b64: &str) -> Result<Signature, SelfUpdateError> {
    yezi_net::minisign_util::decode_signature(signature_b64)
        .map_err(SelfUpdateError::SignatureInvalid)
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
    let pubkey = yezi_net::config::get_project_config()
        .updater
        .pubkey
        .as_str();
    download_and_verify_with_pubkey(update, data_dir, pubkey, cancel_rx, on_progress).await
}

/// On a mirror transport failure only, try the same signed artifact directly.
pub async fn download_release_artifact<F>(
    update: &PendingClientUpdate,
    channel: yezi_model::ReleaseChannel,
    data_dir: &Path,
    cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<PathBuf, SelfUpdateError>
where
    F: FnMut(ClientUpdateProgress) + Send,
{
    let first = download_and_verify(update, data_dir, cancel_rx.clone(), &mut on_progress).await;
    let Some(direct) = super::manifest::direct_mirrored_asset_url(&update.url, channel) else {
        return first;
    };
    if !matches!(first, Err(SelfUpdateError::Download(_))) {
        return first;
    }
    let mut direct_update = update.clone();
    direct_update.url = direct.into();
    download_and_verify(&direct_update, data_dir, cancel_rx, on_progress).await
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
    let final_path = cache_dir.join(&file_name);

    let client = self_update_download_client(&update.url)?;
    let resp = tokio::select! {
        biased;
        _ = crate::installer::downloader_progress::wait_cancelled(cancel_rx.as_mut()) => {
            return Err(SelfUpdateError::Cancelled);
        }
        res = client.get(&update.url).send() => {
            res.map_err(|e| {
                yezi_net::proxy::note_transport_error(&e);
                SelfUpdateError::Download(format!(
                    "请求 {} 失败: {}",
                    yezi_net::log_support::sanitize_url(&update.url),
                    yezi_net::log_support::short_reason(&e.to_string())
                ))
            })?
        }
    };

    if !resp.status().is_success() {
        return Err(SelfUpdateError::Download(format!(
            "{} 返回状态码 {}",
            yezi_net::log_support::sanitize_url(&update.url),
            resp.status()
        )));
    }

    let total = resp.content_length().or(update.size);
    on_progress(ClientUpdateProgress {
        downloaded: 0,
        total,
    });

    let chunk_secs = yezi_net::config::get_project_config()
        .network
        .chunk_timeout_seconds;
    let chunk_timeout = Duration::from_secs(if chunk_secs > 0 { chunk_secs } else { 30 });

    let (mut tmp_guard, mut file) = TempFileGuard::create_in(&cache_dir).await?;
    let tmp_path = tmp_guard.path().to_owned();
    let mut downloaded: u64 = 0;
    let result = async move {
        let mut stream = resp.bytes_stream();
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

        if tokio::fs::try_exists(&final_path).await.unwrap_or(false) {
            let _ = tokio::fs::remove_file(&final_path).await;
        }
        tokio::fs::rename(&tmp_path, &final_path).await?;
        Ok::<_, SelfUpdateError>((downloaded, final_path))
    }
    .await;
    let (downloaded, final_path) = match result {
        Ok(done) => {
            tmp_guard.disarm();
            done
        }
        Err(error) => {
            tmp_guard.cleanup().await;
            return Err(error);
        }
    };

    let mut ev = yezi_net::z_log::WideEvent::new("self_update", "verified");
    ev.field("version", &update.version)
        .field("platform", &update.platform_key)
        .field("bytes", downloaded);
    ev.info();

    Ok(final_path)
}

/// 自更新下载的 per-client `no_proxy` 豁免：下载地址指向运行期加速镜像 host 时直连，
/// 与安装包下载通道的镜像直连口径一致；官方地址继承系统代理。
pub(crate) fn self_update_bypass_hosts(url: &str) -> Vec<String> {
    let mirror_host = yezi_net::proxy::default_mirror_host();
    yezi_net::proxy::proxy_hosts_for(url)
        .into_iter()
        .filter(|h| h.eq_ignore_ascii_case(&mirror_host))
        .collect()
}

/// 按代理签名（含镜像 `no_proxy` 豁免）池化复用的自更新下载 Client；系统代理变化即换键重建。
fn self_update_download_client(url: &str) -> Result<reqwest::Client, SelfUpdateError> {
    yezi_net::client_registry::configured(
        yezi_net::client_registry::PoolKind::SelfUpdate,
        &self_update_bypass_hosts(url),
    )
    .map_err(|e| SelfUpdateError::Download(format!("构建下载客户端失败: {e}")))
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
