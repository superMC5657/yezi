use super::*;
use crate::test_support::{private_tempdir, serve, Reply};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn sample(digest: Option<String>) -> ReleaseAsset {
    serde_json::from_value(serde_json::json!({
        "upstream_id": "22", "name": "app.apk", "size_bytes": 4, "sha256": digest,
        "download_url": "https://github.com/o/r/releases/download/v1/app.apk",
        "os": "android", "arch": "universal", "kind": "apk",
    }))
    .unwrap()
}

async fn fetch(
    asset: &ReleaseAsset,
    url: &str,
    part: &Path,
) -> Result<(u64, String), PrivateError> {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let (_tx, rx) = watch::channel(false);
    receive_private(&client, url, asset, part, rx, |_, _, _| {}).await
}

#[tokio::test]
async fn files_of_unknown_size_are_received_only_for_export() {
    let server = serve(|_| Reply::ok("body")).await;
    let dir = private_tempdir();
    let mut asset = sample(None);
    asset.size_bytes = 0;
    let path = dir.path().join("unknown.part");
    let ok = fetch(&asset, &server.base, &path).await.unwrap();
    assert_eq!(ok, (4, yezi_model::sha256_digest_hex(b"body")));
    let refused = download_private(
        &asset,
        &Mutex::new(MirrorManager::new()),
        &dir.path().join("apk.part"),
        watch::channel(false).1,
        |_, _, _| {},
    )
    .await;
    assert!(matches!(refused, Err(PrivateError::Network)));
}

#[tokio::test]
async fn redirects_are_followed_and_wrong_or_invalid_digests_cannot_publish() {
    let server = serve(|request| {
        if request.starts_with("GET /app.apk ") {
            Reply::status("302 Found").header("Location", "/bytes")
        } else {
            Reply::ok("body")
        }
    })
    .await;
    let url = format!("{}/app.apk", server.base);
    let dir = private_tempdir();
    let path = dir.path().join("first.part");
    let sha = yezi_model::sha256_digest_hex(b"body");
    assert!(matches!(
        fetch(&sample(Some(String::new())), &url, &path).await,
        Err(PrivateError::InvalidDigest)
    ));
    assert_eq!(server.hits(), 0);
    assert!(
        matches!(fetch(&sample(Some("a".repeat(64))), &url, &path).await,
        Err(PrivateError::Mismatch { actual, .. }) if actual == sha)
    );
    assert!(!path.exists());
    let ok = fetch(&sample(Some(sha.to_ascii_uppercase())), &url, &path)
        .await
        .unwrap();
    assert_eq!(ok, (4, sha));
    assert_eq!(sha256_of_file_blocking(&path).unwrap(), ok);
    assert_eq!(server.hits(), 4);
    assert!(
        matches!(fetch(&sample(None), &url, &path).await, Err(PrivateError::Storage(e)) if e.kind() == std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"body");
}

#[tokio::test]
async fn missing_length_is_valid_only_for_the_exact_published_size_without_a_digest() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/test.apk", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for response in [
            "200 OK\r\nContent-Length: 4\r\n\r\nabc",
            "200 OK\r\n\r\nabc",
            "200 OK\r\n\r\nabcde",
            "206 Partial Content\r\n\r\nabcd",
            "200 OK\r\n\r\nabcd",
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                header.push(socket.read_u8().await.unwrap());
            }
            socket
                .write_all(format!("HTTP/1.1 {response}").as_bytes())
                .await
                .unwrap();
        }
    });
    let dir = private_tempdir();
    let path = dir.path().join("test.part");
    for _ in 0..4 {
        assert!(matches!(
            fetch(&sample(None), &url, &path).await,
            Err(PrivateError::Network)
        ));
        assert!(!path.exists());
    }
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut last_progress = None;
    let result = receive_private(
        &client,
        &url,
        &sample(None),
        &path,
        watch::channel(false).1,
        |bytes, total, _| last_progress = Some((bytes, total)),
    )
    .await
    .unwrap();
    assert_eq!(result, (4, yezi_model::sha256_digest_hex(b"abcd")));
    assert_eq!(last_progress, Some((4, 0)));
    server.await.unwrap();
}

#[tokio::test]
async fn cancel_on_last_chunk_then_immediately_retry_does_not_cross_attempts() {
    let server = serve(|_| Reply::ok("body")).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let dir = private_tempdir();
    let path = dir.path().join("old.part");
    let new = dir.path().join("retry.part");
    let (tx, rx) = watch::channel(false);
    let cancelled = receive_private(
        &client,
        &server.base,
        &sample(None),
        &path,
        rx,
        |bytes, total, _| {
            assert_eq!((bytes, total), (4, 4));
            tx.send(true).unwrap();
        },
    )
    .await;
    assert!(matches!(cancelled, Err(PrivateError::Cancelled)));
    fetch(&sample(None), &server.base, &new).await.unwrap();
    assert!(!path.exists());
    assert_eq!(std::fs::read(new).unwrap(), b"body");
}

#[tokio::test]
async fn actual_write_failure_never_returns_a_file_verdict() {
    let dir = private_tempdir();
    let path = dir.path().join("read-only.part");
    std::fs::write(&path, b"kept").unwrap();
    let read_only = tokio::fs::File::open(&path).await.unwrap();
    let mut stream = futures_util::stream::iter([Ok::<_, ()>(b"body")]);
    let result = persist_to_open_file(
        &mut stream,
        read_only,
        None,
        Some(4),
        Duration::from_secs(2),
        None,
        |_| {},
    )
    .await;
    assert!(matches!(result, Err(PersistError::Write { .. })));
    assert_eq!(std::fs::read(path).unwrap(), b"kept");
}

#[tokio::test]
async fn mirror_changes_transport_only_and_private_download_rejects_plaintext() {
    let dir = private_tempdir();
    let mirror = Mutex::new(MirrorManager::new());
    let mut asset = sample(Some("a".repeat(64)));
    let bound = asset.clone();
    let direct = asset_route(&mirror, &asset).unwrap();
    assert_eq!(direct.url, asset.download_url);
    assert!(direct.bypass_hosts().is_empty());
    assert!(mirror
        .lock()
        .unwrap()
        .apply_initial_mirror("https://mirror.example.org"));
    let mirrored = asset_route(&mirror, &asset).unwrap();
    assert_eq!(
        mirrored.url,
        format!("https://mirror.example.org/{}", asset.download_url)
    );
    assert_eq!(mirrored.bypass_hosts(), ["mirror.example.org"]);
    assert_eq!(asset, bound);
    let server = serve(|_| Reply::ok("body")).await;
    asset.download_url = server.base.clone();
    let part = dir.path().join("test.part");
    assert!(matches!(
        download_private(
            &asset,
            &mirror,
            &part,
            watch::channel(false).1,
            |_, _, _| {}
        )
        .await,
        Err(PrivateError::Network)
    ));
    let pool = configured(PoolKind::SecureDownload, &[]).unwrap();
    assert!(pool.get(&server.base).send().await.is_err());
    assert_eq!(server.hits(), 0);
    assert!(!part.exists());
}
