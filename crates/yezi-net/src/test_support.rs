//! 单测共享夹具，包括本地 HTTP 服务、代理快照和临时目录。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Windows 夹具集中在本地应用数据目录，避免系统临时目录的 8.3 短路径干扰安装校验。
/// macOS 只解析临时根目录中的符号链接，保留夹具内部用于验证拒绝行为的链接。
pub fn private_tempdir() -> tempfile::TempDir {
    #[cfg(windows)]
    let dir = windows_tempdir();
    #[cfg(target_os = "macos")]
    let dir = std::env::temp_dir()
        .canonicalize()
        .and_then(tempfile::tempdir_in);
    #[cfg(not(any(windows, target_os = "macos")))]
    let dir = tempfile::tempdir();
    dir.expect("create private test directory")
}

#[cfg(windows)]
fn windows_tempdir() -> std::io::Result<tempfile::TempDir> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .expect("Windows tests require an absolute LOCALAPPDATA path")
        .join("yezi-tests");
    std::fs::create_dir_all(&root)?;
    let dir = tempfile::tempdir_in(root)?;
    restrict_to_owner(dir.path())?;
    Ok(dir)
}

/// LocalAppData 可能向子目录授予其他用户读取权。仅为新建的空夹具设置可继承的
/// 所有者权限，避免安装备份的隐私校验依赖本机的目录权限配置。
#[cfg(windows)]
fn restrict_to_owner(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            AddAccessAllowedAceEx,
            Authorization::{GetSecurityInfo, SetSecurityInfo, SE_FILE_OBJECT},
            InitializeAcl, ACL_REVISION, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        },
        Storage::FileSystem::{
            FILE_ALL_ACCESS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            READ_CONTROL, WRITE_DAC,
        },
    };

    let dir = std::fs::File::options()
        .access_mode(READ_CONTROL | WRITE_DAC)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let handle = dir.as_raw_handle();
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: 句柄在两次调用期间有效。所有者 SID 由 descriptor 持有，复制进
    // DWORD 对齐的 ACL 后释放 descriptor。ACL 空间足够容纳一个最大长度 SID。
    unsafe {
        let status = GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status as i32));
        }
        let mut buffer = [0u32; 32];
        let acl = buffer.as_mut_ptr().cast();
        let result = (|| {
            if owner.is_null() {
                return Err(std::io::Error::other("test directory has no owner"));
            }
            if InitializeAcl(acl, std::mem::size_of_val(&buffer) as u32, ACL_REVISION) == 0
                || AddAccessAllowedAceEx(
                    acl,
                    ACL_REVISION,
                    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                    FILE_ALL_ACCESS,
                    owner,
                ) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            let status = SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null_mut(),
            );
            if status != 0 {
                return Err(std::io::Error::from_raw_os_error(status as i32));
            }
            Ok(())
        })();
        LocalFree(descriptor);
        result
    }
}

#[cfg(all(test, windows))]
#[test]
fn private_tempdir_is_scoped_to_local_app_data() {
    let root =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("yezi-tests");
    let dir = private_tempdir();
    let path = dir.path().to_owned();
    assert_eq!(path.parent(), Some(root.as_path()));
    assert!(path.is_dir());
    drop(dir);
    assert!(!path.exists());
}

/// 测试服务的一次回复。
#[derive(Clone)]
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
