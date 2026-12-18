use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 异步落盘关键路径的执行结果。
/// 携带调用方记录日志与发送 `yezi://download-progress` 事件所需的全部上下文。
#[derive(Debug)]
pub enum PersistError<E> {
    Create(std::io::Error),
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
pub async fn sha256_of_file(path: &Path) -> std::io::Result<(u64, String)> {
    sha256_of_file_cancellable(path, None).await
}

pub(super) async fn sha256_of_file_cancellable(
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

pub(super) fn sha256_of_file_blocking(path: &Path) -> std::io::Result<(u64, String)> {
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
    Ok((len, hex::encode(hasher.finalize())))
}

/// 已下载跳过判定（纯函数）：只认 SHA256——本地存在且大小>0，且与期望哈希一致。
/// 无期望哈希一律不跳过（由调用方保证只在期望非空时调用）。
pub fn should_skip_download(local_len: u64, local_hash: &str, expected_sha256: &str) -> bool {
    local_len > 0
        && !expected_sha256.trim().is_empty()
        && yezi_model::verify_sha256_str(local_hash, expected_sha256)
}

/// 根据期望 SHA-256 是否存在生成下载终态（`verified` 或 `completed_unverified`）及说明文案。
pub fn verify_terminal_state(
    expected_sha256: Option<&str>,
    actual_hash: &str,
) -> (yezi_model::models::DownloadState, String) {
    match expected_sha256 {
        Some(expected) if !expected.trim().is_empty() => (
            yezi_model::models::DownloadState::Verified,
            format!("已通过官方 SHA-256 完整性校验: {actual_hash}"),
        ),
        _ => (
            yezi_model::models::DownloadState::CompletedUnverified,
            format!("上游未提供官方校验清单，已记录本地计算 SHA-256: {actual_hash}"),
        ),
    }
}

/// 单次下载任务的日志/追踪元数据（由起止、跳过与失败宽事件共用）。
#[derive(Clone, Copy)]
pub struct DownloadTraceMeta<'a> {
    pub task_id: &'a str,
    pub dl_trace: &'a str,
    pub dl_host: &'a str,
    pub log_file: &'a str,
    pub download_url: &'a str,
    pub started: Instant,
}

impl<'a> DownloadTraceMeta<'a> {
    /// 构造 `[download]` 宽事件并预填任务标识、文件名与追踪号；`with_duration` 为 true 时附带耗时。
    pub fn wide_event(self, action: &str, with_duration: bool) -> yezi_net::z_log::WideEvent {
        let mut ev = yezi_net::z_log::WideEvent::new("download", action);
        if with_duration {
            ev = ev.with_started(self.started);
        }
        ev.field("id", self.task_id)
            .field("file", self.log_file)
            .field("t", self.dl_trace);
        ev
    }
}

/// 已下载命中的终态收尾上下文：补发与正常成功一致的终态事件
/// （`verified`/`completed_unverified`）并直接返回，不发起/不消费网络 body。
pub struct SkipDone<'a> {
    pub meta: DownloadTraceMeta<'a>,
    pub path: PathBuf,
    pub hash: String,
    pub size: u64,
    pub expected: Option<&'a str>,
}

impl<'a> SkipDone<'a> {
    pub fn finish_with(
        self,
        mut emit: impl FnMut(u64, u64, u64, yezi_model::models::DownloadState, Option<String>),
    ) -> Result<(PathBuf, String), String> {
        let (verified_state, verified_msg) = verify_terminal_state(self.expected, &self.hash);
        emit(self.size, self.size, 0, verified_state, Some(verified_msg));
        let mut ev = self.meta.wide_event("skipped", true);
        ev.field("bytes", self.size)
            .dev("host", self.meta.dl_host)
            .dev("reason", "sha256_match");
        ev.info();
        Ok((self.path, self.hash))
    }
}

pub(crate) async fn wait_cancelled(rx: Option<&mut tokio::sync::watch::Receiver<bool>>) {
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

pub async fn persist_stream_to_file<S, B, E>(
    stream: &mut S,
    tmp_path: &Path,
    expected_sha256: Option<&str>,
    chunk_timeout: std::time::Duration,
    on_progress: impl FnMut(u64),
) -> Result<(u64, String), PersistError<E>>
where
    S: futures_util::Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
{
    persist_stream_to_file_cancellable(
        stream,
        tmp_path,
        expected_sha256,
        chunk_timeout,
        None,
        on_progress,
    )
    .await
}

pub async fn persist_stream_to_file_cancellable<S, B, E>(
    stream: &mut S,
    tmp_path: &Path,
    expected_sha256: Option<&str>,
    chunk_timeout: std::time::Duration,
    cancel_rx: Option<&mut tokio::sync::watch::Receiver<bool>>,
    on_progress: impl FnMut(u64),
) -> Result<(u64, String), PersistError<E>>
where
    S: futures_util::Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
{
    if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        return Err(PersistError::Cancelled { downloaded: 0 });
    }
    let (mut temporary, file) = super::downloader_http::TempFileGuard::create_exact(tmp_path)
        .await
        .map_err(PersistError::Create)?;
    let result = persist_to_open_file(
        stream,
        file,
        expected_sha256,
        chunk_timeout,
        cancel_rx,
        on_progress,
    )
    .await;
    if result.is_ok() {
        temporary.disarm();
    } else {
        temporary.cleanup().await;
    }
    result
}

pub(super) async fn persist_to_open_file<S, B, E>(
    stream: &mut S,
    mut file: tokio::fs::File,
    expected_sha256: Option<&str>,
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
    let actual_hash = hex::encode(hasher.finalize());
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

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use std::time::Duration;

    fn test_chunks() -> Vec<Vec<u8>> {
        vec![b"hello ".to_vec(), b"world".to_vec(), b"!".to_vec()]
    }

    fn sha256_of(data: &[u8]) -> String {
        yezi_model::sha256_digest_hex(data)
    }

    #[test]
    fn download_persist_waits_for_final_write_before_returning_verified_bytes() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("archive.zip");
            let mut bytes = [0u8; 22];
            bytes[..4].copy_from_slice(b"PK\x05\x06"); // 空 ZIP 的 EOCD
            let hash = sha256_of(&bytes);
            // 文件创建后占住唯一的阻塞线程，让最后一笔写入排队，直到测试放行。
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let (queued, blocked) = tokio::sync::oneshot::channel();
            let mut stream = Box::pin(stream::once(async move {
                let (started, ready) = tokio::sync::oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    started.send(()).unwrap();
                    let _ = wait.recv();
                });
                ready.await.unwrap();
                queued.send(()).unwrap();
                Ok::<_, String>(bytes)
            }));
            let persist = persist_stream_to_file(
                &mut stream,
                &path,
                Some(&hash),
                Duration::from_secs(5),
                |_| {},
            );
            tokio::pin!(persist);
            tokio::select! {
                biased;
                result = &mut persist => panic!("returned before the final write: {result:?}"),
                result = blocked => result.unwrap(),
            }
            drop(release);
            assert_eq!(persist.await.unwrap().0, bytes.len() as u64);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        });
    }

    #[tokio::test]
    async fn download_persist_writes_bytes_and_reports_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        let chunks = test_chunks();
        let expected_bytes = chunks.concat();
        let mut stream = stream::iter(chunks.into_iter().map(Ok::<_, String>));
        let mut progress: Vec<u64> = Vec::new();
        let (downloaded, hash) =
            persist_stream_to_file(&mut stream, &path, None, Duration::from_secs(5), |n| {
                progress.push(n)
            })
            .await
            .expect("persist should succeed");
        assert_eq!(downloaded, expected_bytes.len() as u64);
        let on_disk = tokio::fs::read(&path).await.unwrap();
        assert_eq!(on_disk, expected_bytes);
        assert_eq!(hash, sha256_of(&expected_bytes));
        assert_eq!(progress.last().copied(), Some(downloaded));
    }

    #[tokio::test]
    async fn download_persist_matching_hash_ok() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        let chunks = test_chunks();
        let expected_bytes = chunks.concat();
        let good_hash = sha256_of(&expected_bytes);
        let mut stream = stream::iter(chunks.into_iter().map(Ok::<_, String>));
        let (downloaded, hash) = persist_stream_to_file(
            &mut stream,
            &path,
            Some(&good_hash),
            Duration::from_secs(5),
            |_| {},
        )
        .await
        .expect("matching hash should succeed");
        assert_eq!(downloaded, expected_bytes.len() as u64);
        assert_eq!(hash, good_hash);
        assert!(path.exists());
    }

    #[tokio::test]
    async fn download_persist_hash_mismatch_aborts_and_deletes_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        let chunks = test_chunks();
        let mut stream = stream::iter(chunks.into_iter().map(Ok::<_, String>));
        let wrong = "0".repeat(64);
        let err = persist_stream_to_file(
            &mut stream,
            &path,
            Some(&wrong),
            Duration::from_secs(5),
            |_| {},
        )
        .await
        .expect_err("mismatch must fail");
        match err {
            PersistError::Tampered { .. } => {}
            _ => panic!("expected Tampered"),
        }
        assert!(!path.exists(), "file must be deleted on hash mismatch");
    }

    #[tokio::test]
    async fn download_persist_stream_error_aborts_and_deletes_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.bin");
        let items: Vec<Result<Vec<u8>, String>> =
            vec![Ok(b"partial".to_vec()), Err("boom".to_string())];
        let mut stream = stream::iter(items);
        let err = persist_stream_to_file(&mut stream, &path, None, Duration::from_secs(5), |_| {})
            .await
            .expect_err("stream error must fail");
        match err {
            PersistError::Stream { .. } => {}
            _ => panic!("expected Stream error"),
        }
        assert!(!path.exists(), "file must be deleted on stream error");
    }

    #[test]
    fn download_skip_existing_file_decision() {
        let data = b"hello world!".to_vec();
        let good = sha256_of(&data);
        let bad = "0".repeat(64);
        let len = data.len() as u64;
        // 命中：大小>0 且哈希一致（零网络）。
        assert!(should_skip_download(len, &good, &good));
        // 大小写不敏感同样命中。
        assert!(should_skip_download(len, &good.to_uppercase(), &good));
        // 哈希不匹配 → 重下覆盖。
        assert!(!should_skip_download(len, &bad, &good));
        // 空文件 → 重下。
        assert!(!should_skip_download(0, &good, &good));
        // 期望哈希为空 → 重下（无期望哈希一律不跳过）。
        assert!(!should_skip_download(len, &good, ""));
        assert!(!should_skip_download(len, &good, "  "));
    }

    #[test]
    fn verify_terminal_state_without_manifest_is_completed_unverified() {
        // fetch→verify 契约终态：manifest 缺失（`extract_checksums_map` 给空表 →
        // 期望哈希缺席）时归 `completed_unverified`，不得虚假声明已校验。
        let (state, msg) = verify_terminal_state(None, "abc123");
        assert_eq!(state, "completed_unverified");
        assert!(msg.contains("abc123"));
        let (state, _) = verify_terminal_state(Some(""), "abc123");
        assert_eq!(state, "completed_unverified");
        let (state, _) = verify_terminal_state(Some("   "), "abc123");
        assert_eq!(state, "completed_unverified");
        // 期望哈希在场 → verified（`SkipDone`/下载终态一致）。
        let (state, msg) = verify_terminal_state(Some("ABC123"), "abc123");
        assert_eq!(state, "verified");
        assert!(msg.contains("abc123"));
    }

    #[tokio::test]
    async fn download_persist_cancelled_mid_stream_deletes_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancelled.bin");
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let mut s = Box::pin(async_stream_with_cancel(tx));
        let err = persist_stream_to_file_cancellable(
            &mut s,
            &path,
            None,
            Duration::from_secs(5),
            Some(&mut rx),
            |_| {},
        )
        .await
        .expect_err("cancelled stream must abort");
        match err {
            PersistError::Cancelled { downloaded } => assert_eq!(downloaded, 5),
            other => panic!("expected Cancelled, got {other:?}"),
        }
        assert!(!path.exists(), "temp file must be deleted when cancelled");
    }

    fn async_stream_with_cancel(
        tx: tokio::sync::watch::Sender<bool>,
    ) -> impl futures_util::Stream<Item = Result<Vec<u8>, String>> {
        let mut step = 0u8;
        futures_util::stream::poll_fn(move |_cx| {
            use std::task::Poll;
            if step == 0 {
                step = 1;
                Poll::Ready(Some(Ok(b"hello".to_vec())))
            } else {
                let _ = tx.send(true);
                Poll::Pending
            }
        })
    }
}
