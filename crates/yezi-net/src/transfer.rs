//! 受控下载共用的请求、流式写入、SHA-256 校验和取消。文件发布由各自的业务层负责。
use crate::{
    client_registry::{configured, PoolKind},
    mirror::{MirrorManager, ResolvedDownloadUrl},
};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use yezi_model::models::ReleaseAsset;

/// 下载引擎据此发布终态并决定是否可以重试。
#[derive(Debug)]
pub enum PersistError<E> {
    Create(std::io::Error),
    WrongSize {
        downloaded: u64,
    },
    Stream {
        downloaded: u64,
        source: E,
    },
    Timeout {
        downloaded: u64,
    },
    Write {
        downloaded: u64,
        source: std::io::Error,
    },
    Tampered {
        downloaded: u64,
        expected: String,
        actual: String,
    },
    Cancelled {
        downloaded: u64,
    },
}

/// 计算已存在文件的 `(大小, SHA-256 hex)`，供“已下载跳过”校验与回填返回哈希。
/// 在阻塞线程池中经 `BufReader` 顺序读取，避免逐块异步读调度。
pub async fn sha256_of_file_cancellable(
    path: &Path,
    cancel: Option<tokio::sync::watch::Receiver<bool>>,
) -> std::io::Result<(u64, String)> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        hash_chunks(&path, || cancel.as_ref().is_some_and(|rx| *rx.borrow()))
    })
    .await
    .map_err(std::io::Error::other)?
}

pub fn sha256_of_file_blocking(path: &Path) -> std::io::Result<(u64, String)> {
    hash_chunks(path, || false)
}

fn hash_chunks(path: &Path, cancelled: impl Fn() -> bool) -> std::io::Result<(u64, String)> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::with_capacity(256 * 1024, std::fs::File::open(path)?);
    let mut hasher = Sha256::new();
    let mut len: u64 = 0;
    loop {
        if cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "download cancelled",
            ));
        }
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        hasher.update(chunk);
        let n = chunk.len();
        len += n as u64;
        reader.consume(n);
    }
    Ok((len, format!("{:x}", hasher.finalize())))
}

pub async fn wait_cancelled(rx: Option<&mut tokio::sync::watch::Receiver<bool>>) {
    let Some(rx) = rx else {
        std::future::pending::<()>().await;
        return;
    };
    loop {
        if *rx.borrow_and_update() {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
            return;
        }
    }
}

pub async fn persist_to_open_file<S, B, E>(
    stream: &mut S,
    mut file: tokio::fs::File,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    chunk_timeout: std::time::Duration,
    mut cancel_rx: Option<&mut tokio::sync::watch::Receiver<bool>>,
    mut on_progress: impl FnMut(u64),
) -> Result<(u64, String), PersistError<E>>
where
    S: futures_util::Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
{
    use tokio::io::AsyncWriteExt;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    loop {
        let chunk_opt = tokio::select! {
            biased;
            _ = wait_cancelled(cancel_rx.as_deref_mut()) => {
                drop(file);
                return Err(PersistError::Cancelled { downloaded });
            }
            res = tokio::time::timeout(chunk_timeout, stream.next()) => match res {
                Ok(Some(Ok(chunk))) => Some(chunk),
                Ok(Some(Err(e))) => {
                    drop(file);
                    return Err(PersistError::Stream {
                        downloaded,
                        source: e,
                    });
                }
                Ok(None) => None,
                Err(_) => {
                    drop(file);
                    return Err(PersistError::Timeout { downloaded });
                }
            }
        };
        let chunk = match chunk_opt {
            Some(c) => c,
            None => break,
        };
        let bytes = chunk.as_ref();
        if expected_size.is_some_and(|size| bytes.len() as u64 > size - downloaded) {
            return Err(PersistError::WrongSize { downloaded });
        }
        if let Err(e) = file.write_all(bytes).await {
            return Err(PersistError::Write {
                downloaded,
                source: e,
            });
        }
        hasher.update(bytes);
        downloaded += bytes.len() as u64;
        on_progress(downloaded);
    }
    // Tokio 的最后一笔写入可能仍在后台执行，调用方拿到结果就会重命名并读取文件。
    if let Err(source) = file.flush().await {
        drop(file);
        return Err(PersistError::Write { downloaded, source });
    }
    drop(file);
    if expected_size.is_some_and(|size| size != downloaded) {
        return Err(PersistError::WrongSize { downloaded });
    }
    let actual_hash = format!("{:x}", hasher.finalize());
    if let Some(expected) = expected_sha256 {
        let exp_clean = expected.trim();
        if !exp_clean.is_empty() && !yezi_model::verify_sha256_str(&actual_hash, exp_clean) {
            return Err(PersistError::Tampered {
                downloaded,
                expected: exp_clean.to_lowercase(),
                actual: actual_hash,
            });
        }
    }
    Ok((downloaded, actual_hash))
}

pub fn asset_route(
    mirrors: &Mutex<MirrorManager>,
    asset: &ReleaseAsset,
) -> Result<ResolvedDownloadUrl, String> {
    Ok(mirrors
        .lock()
        .map_err(|e| e.to_string())?
        .rewrite_installer_asset_url_resolved(&asset.download_url))
}

#[derive(Debug)]
pub enum RequestError {
    Cancelled,
    Failed(String),
}

/// 下载无整包超时。响应头与后续每个分块各有独立的空闲期限。
pub async fn request(
    client: &reqwest::Client,
    url: &str,
    idle: Duration,
    cancel: Option<&mut watch::Receiver<bool>>,
) -> Result<reqwest::Response, RequestError> {
    let response = tokio::select! {
        biased;
        _ = wait_cancelled(cancel) => return Err(RequestError::Cancelled),
        result = tokio::time::timeout(idle, client.get(url).send()) => result,
    };
    match response {
        Err(_) => {
            crate::proxy::invalidate_proxy_snapshot();
            Err(RequestError::Failed(format!(
                "等待下载响应头超时（{} 秒）",
                idle.as_secs()
            )))
        }
        Ok(Err(error)) => {
            crate::proxy::note_transport_error(&error);
            // reqwest 原始错误可能包含带签名的 URL。
            let reason = crate::log_support::http_err_reason(&error);
            Err(RequestError::Failed(if error.is_connect() {
                format!("无法连接下载服务器: {reason}")
            } else {
                format!("发送下载请求失败: {reason}")
            }))
        }
        Ok(Ok(response)) if !response.status().is_success() => Err(RequestError::Failed(format!(
            "下载请求失败，HTTP 状态码: {}",
            response.status()
        ))),
        Ok(Ok(response)) => Ok(response),
    }
}

/// 同一次响应的进度节流，末块立即上报。没有 Content-Length 时总量为零。
pub async fn write_response(
    response: reqwest::Response,
    file: tokio::fs::File,
    expected_sha256: Option<&str>,
    expected_size: Option<u64>,
    idle: Duration,
    cancel: Option<&mut watch::Receiver<bool>>,
    mut progress: impl FnMut(u64, u64, u64),
) -> Result<(u64, String), PersistError<reqwest::Error>> {
    let total = response.content_length().unwrap_or(0);
    let mut last_emit = Instant::now();
    let mut last_bytes = 0;
    persist_to_open_file(
        &mut response.bytes_stream(),
        file,
        expected_sha256,
        expected_size,
        idle,
        cancel,
        |downloaded| {
            if last_emit.elapsed().as_millis() >= 200
                || (total > 0 && downloaded == total)
                || expected_size == Some(downloaded)
            {
                let elapsed_secs = last_emit.elapsed().as_secs_f64().max(0.001);
                let speed = ((downloaded - last_bytes) as f64 / elapsed_secs) as u64;
                progress(downloaded, total, speed);
                last_emit = Instant::now();
                last_bytes = downloaded;
            }
        },
    )
    .await
}

#[derive(Debug)]
pub enum PrivateError {
    Cancelled,
    Mismatch { expected: String, actual: String },
    InvalidDigest,
    Network,
    Storage(std::io::Error),
}

/// 只接收核心已经复核的资产和私有路径。成功交还临时文件，调用方决定何时发布。
pub async fn download_private(
    asset: &ReleaseAsset,
    mirrors: &Mutex<MirrorManager>,
    temporary: &Path,
    cancel: watch::Receiver<bool>,
    progress: impl FnMut(u64, u64, u64),
) -> Result<(u64, String), PrivateError> {
    if asset.size_bytes == 0 {
        return Err(PrivateError::Network);
    }
    download_for_export(asset, mirrors, temporary, cancel, progress).await
}

/// 供用户自行保存的文件。部分托管源不给出大小，此时不核对长度，由调用方标为未校验。
pub async fn download_for_export(
    asset: &ReleaseAsset,
    mirrors: &Mutex<MirrorManager>,
    temporary: &Path,
    cancel: watch::Receiver<bool>,
    progress: impl FnMut(u64, u64, u64),
) -> Result<(u64, String), PrivateError> {
    if !asset.download_url.starts_with("https://") {
        return Err(PrivateError::Network);
    }
    let route = asset_route(mirrors, asset).map_err(|_| PrivateError::Network)?;
    let client = configured(PoolKind::SecureDownload, &route.bypass_hosts())
        .map_err(|_| PrivateError::Network)?;
    receive_private(&client, &route.url, asset, temporary, cancel, progress).await
}

async fn receive_private(
    client: &reqwest::Client,
    url: &str,
    asset: &ReleaseAsset,
    temporary: &Path,
    mut cancel: watch::Receiver<bool>,
    progress: impl FnMut(u64, u64, u64),
) -> Result<(u64, String), PrivateError> {
    if asset
        .sha256
        .as_deref()
        .is_some_and(|v| !yezi_model::digest::is_sha256_hex(v))
    {
        return Err(PrivateError::InvalidDigest);
    }
    let idle = Duration::from_secs(
        crate::config::get_project_config()
            .network
            .chunk_timeout_seconds,
    );
    let expected_size = (asset.size_bytes > 0).then_some(asset.size_bytes);
    let response = request(client, url, idle, Some(&mut cancel))
        .await
        .map_err(|e| match e {
            RequestError::Cancelled => PrivateError::Cancelled,
            RequestError::Failed(_) => PrivateError::Network,
        })?;
    if response.status() != reqwest::StatusCode::OK
        || expected_size
            .zip(response.content_length())
            .is_some_and(|(size, len)| size != len)
    {
        return Err(PrivateError::Network);
    }

    // 在同一工作线程创建文件和清理守卫，Future 被丢弃时也只删除本次独占的文件。
    let path = temporary.to_owned();
    let (file, mut guard) = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::create_new(&path)?;
        Ok((file, tempfile::TempPath::try_from_path(path)?))
    })
    .await
    .map_err(|e| PrivateError::Storage(std::io::Error::other(e)))?
    .map_err(PrivateError::Storage)?;
    let result = write_response(
        response,
        tokio::fs::File::from_std(file),
        asset.sha256.as_deref(),
        expected_size,
        idle,
        Some(&mut cancel),
        progress,
    )
    .await;
    match result {
        Ok(_) if *cancel.borrow() => Err(PrivateError::Cancelled),
        Ok(result) => {
            guard.disable_cleanup(true);
            Ok(result)
        }
        Err(PersistError::Cancelled { .. }) => Err(PrivateError::Cancelled),
        Err(PersistError::Create(source) | PersistError::Write { source, .. }) => {
            Err(PrivateError::Storage(source))
        }
        Err(PersistError::Tampered {
            expected, actual, ..
        }) => Err(PrivateError::Mismatch { expected, actual }),
        Err(
            PersistError::Stream { .. }
            | PersistError::WrongSize { .. }
            | PersistError::Timeout { .. },
        ) => Err(PrivateError::Network),
    }
}

#[cfg(test)]
mod tests;
