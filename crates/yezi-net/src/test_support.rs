//! 单测共享夹具，包括本地 HTTP 服务、代理快照和临时目录。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Windows 下在用户配置目录创建夹具，继承其 ACL，避免系统临时目录的 8.3 短路径干扰安装校验。
/// macOS 只解析临时根目录中的符号链接，保留夹具内部用于验证拒绝行为的链接。
pub fn private_tempdir() -> tempfile::TempDir {
    #[cfg(windows)]
    let dir = tempfile::tempdir_in(std::env::home_dir().expect("missing Windows user profile"));
    #[cfg(target_os = "macos")]
    let dir = std::env::temp_dir()
        .canonicalize()
        .and_then(tempfile::tempdir_in);
    #[cfg(not(any(windows, target_os = "macos")))]
    let dir = tempfile::tempdir();
    dir.expect("create private test directory")
}

/// 测试服务的一次回复。
pub struct Reply {
    status: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Reply {
    pub fn status(status: &'static str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self::status("200 OK").body(body)
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn encode(&self) -> Vec<u8> {
        let mut head = format!("HTTP/1.1 {}\r\n", self.status);
        for (k, v) in &self.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.body.len()
        ));
        let mut out = head.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

/// 运行中的本地测试服务：`base` 形如 `http://127.0.0.1:port`，记录每次请求的原始报文。
pub struct TestServer {
    pub base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl TestServer {
    /// 已收到的请求原文（请求行 + 头；[`serve_concurrent`] 含正文）。
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().map(|r| r.clone()).unwrap_or_default()
    }

    pub fn hits(&self) -> usize {
        self.requests().len()
    }
}

/// 启动本地测试服务：每个连接读一次请求，交给 `handler` 生成回复后关闭连接。
pub async fn serve<F>(handler: F) -> TestServer
where
    F: Fn(&str) -> Reply + Send + Sync + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            if let Ok(mut r) = seen.lock() {
                r.push(req.clone());
            }
            let _ = sock.write_all(&handler(&req).encode()).await;
        }
    });
    TestServer {
        base: format!("http://{addr}"),
        requests,
    }
}

/// 读完一次请求（头 + `Content-Length` 正文）；对端提前关闭或头部超过 64KiB 返回 `None`。
async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<String> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(head) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let body = String::from_utf8_lossy(&raw[..head])
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, len)| len.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if raw.len() >= head + 4 + body {
                return Some(String::from_utf8_lossy(&raw).into_owned());
            }
        } else if raw.len() > 64 * 1024 {
            return None;
        }
        let n = sock.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
}

/// Loopback fixture for tests that hold one response until another connection
/// completes. The ordinary `serve` fixture deliberately remains serial.
pub async fn serve_concurrent<F, Fut>(handler: F) -> TestServer
where
    F: Fn(String) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Reply> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let handler = handler.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let Some(req) = read_request(&mut sock).await else {
                    return;
                };
                if let Ok(mut r) = seen.lock() {
                    r.push(req.clone());
                }
                let response = handler(req).await;
                let _ = sock.write_all(&response.encode()).await;
            });
        }
    });
    TestServer {
        base: format!("http://{addr}"),
        requests,
    }
}

/// 绑定后立即释放的本地端口：连接必然被拒（传输错误样例）。
pub fn dead_addr() -> SocketAddr {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

/// 常用代理快照样例：http/https 均指向 `url`，来源为 Windows 注册表。
pub fn proxied_snapshot(url: &str) -> crate::proxy::ProxySnapshot {
    crate::proxy::ProxySnapshot {
        http: Some(url.to_string()),
        https: Some(url.to_string()),
        all: None,
        no_proxy_entries: Vec::new(),
        source: crate::proxy::ProxySource::Windows,
    }
}
