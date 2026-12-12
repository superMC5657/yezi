//! 单实例锁、冷/热启动深链转发与系统 URL 事件桥接。
//!
//! - Windows：用户作用域 + 通道区分命名管道 `\\.\pipe\<effective_id>.single_instance.<user_sid_hash>`；
//! - macOS / Linux：`<app_data_dir>/yezi.sock` Unix Domain Socket，绑定冲突时探测连通性并清理陈旧 socket；
//! - 帧格式：`[4 字节大端 u32 长度][UTF-8 载荷]`，上限 [`MAX_IPC_PAYLOAD_LEN`]（超限直接丢弃），服务端回写 2s 超时 ACK。

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use yezi_core::deeplink::MAX_DEEPLINK_LEN;

/// IPC 单条载荷上限（与 `deeplink.rs::MAX_DEEPLINK_LEN` 保持同口径）。
pub const MAX_IPC_PAYLOAD_LEN: usize = MAX_DEEPLINK_LEN;
const ACK_BYTES: &[u8] = b"YEZI_ACK\n";
const CLIENT_ACK_TIMEOUT: Duration = Duration::from_secs(2);

/// 主实例收到的热启动或系统 URL 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEvent {
    /// 仅激活并置顶主窗口（无深链参数）。
    Wake,
    /// 激活主窗口并路由消费一条 `yezi://...` 深链。
    DeepLink(String),
}

/// 平台端点描述符（便于测试中验证通道与作用域隔离）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEndpoint {
    WindowsPipe(String),
    UnixSocket(PathBuf),
}

impl IpcEndpoint {
    pub fn as_str_lossy(&self) -> String {
        match self {
            Self::WindowsPipe(name) => name.clone(),
            Self::UnixSocket(p) => p.to_string_lossy().into_owned(),
        }
    }
}

/// 根据 `[app].identifier`、`[app].channel`、用户标识与数据目录计算 Windows 命名管道名称
/// （确保 `preview` 与 `stable` 以及不同 `YEZI_DATA_DIR` 均严格隔离）。
pub fn windows_pipe_name_for_dir(
    identifier: &str,
    channel: &str,
    user_key: &str,
    data_dir: &Path,
) -> String {
    let base = identifier.trim();
    let id = if base.is_empty() {
        "com.yezi.app"
    } else {
        base
    };
    let effective_id = if channel.trim().eq_ignore_ascii_case("preview") {
        format!("{id}.preview")
    } else {
        id.to_string()
    };
    let normalized_dir = data_dir
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(user_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_dir.as_bytes());
    let digest = hex::encode(hasher.finalize());
    let short_hash = &digest[..16];
    format!(r"\\.\pipe\{effective_id}.single_instance.{short_hash}")
}

/// 根据 `[app].identifier`、`[app].channel` 与用户标识计算 Windows 命名管道名称（确保 `preview` 与 `stable` 严格隔离）。
pub fn windows_pipe_name_for(identifier: &str, channel: &str, user_key: &str) -> String {
    windows_pipe_name_for_dir(identifier, channel, user_key, Path::new(""))
}

/// 根据通道数据目录生成 Unix Domain Socket 路径（`preview` 目录自带 `.preview` 后缀）。
pub fn unix_socket_path_for(data_dir: &Path) -> PathBuf {
    data_dir.join("yezi.sock")
}

/// 生成当前宿主用户的唯一键（Windows 优先读取当前进程 Token User SID，失败回退 `USERDOMAIN\USERNAME`）。
pub fn current_user_scope_key() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Some(sid_hex) = query_current_process_sid_hex() {
            return sid_hex;
        }
        let domain = std::env::var("USERDOMAIN").unwrap_or_default();
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "unknown".to_string());
        format!("{domain}\\{user}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_else(|_| "uid-fallback".to_string())
    }
}

#[cfg(target_os = "windows")]
fn query_current_process_sid_hex() -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let token_user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        if token_user.User.Sid.is_null() {
            return None;
        }
        let sid_len = GetLengthSid(token_user.User.Sid) as usize;
        if sid_len == 0 || sid_len > 256 {
            return None;
        }
        let sid_bytes = std::slice::from_raw_parts(token_user.User.Sid as *const u8, sid_len);
        Some(hex::encode(sid_bytes))
    }
}

/// 基于给定通道与数据目录解析生产端 IPC 端点（不依赖已引导的 `CoreRuntime`）。
pub fn default_ipc_endpoint(data_dir: &Path, channel: &str) -> IpcEndpoint {
    #[cfg(target_os = "windows")]
    {
        let app = yezi_core::config::active_process_app_config();
        let user_key = current_user_scope_key();
        IpcEndpoint::WindowsPipe(windows_pipe_name_for_dir(
            &app.identifier,
            channel,
            &user_key,
            data_dir,
        ))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = channel;
        IpcEndpoint::UnixSocket(unix_socket_path_for(data_dir))
    }
}

/// 从命令行参数扫描第一个 `yezi://` 深链（与 `yezi_core::services::system::get_cli_deep_link` 口径一致）。
pub fn find_cli_deep_link_arg() -> Option<String> {
    std::env::args().skip(1).find_map(|arg| {
        arg.get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("yezi://"))
            .then_some(arg)
    })
}

/// 单实例守卫：持有主实例接收线程并在 Drop 时置停。
pub struct SingleInstanceGuard {
    stop: Arc<AtomicBool>,
    endpoint: IpcEndpoint,
    _join: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // 服务线程阻塞在 `ConnectNamedPipe` / `accept` 上，置停标志后发起一次空连接把它唤醒退出
        wake_server(&self.endpoint);
        if let IpcEndpoint::UnixSocket(ref sock) = self.endpoint {
            let _ = std::fs::remove_file(sock);
        }
    }
}

/// 以一次立即断开的空连接唤醒阻塞中的服务线程（尽力而为，失败说明服务端已不在等待）。
fn wake_server(endpoint: &IpcEndpoint) {
    match endpoint {
        #[cfg(target_os = "windows")]
        IpcEndpoint::WindowsPipe(name) => wake_windows_pipe(name),
        #[cfg(unix)]
        IpcEndpoint::UnixSocket(path) => {
            let _ = std::os::unix::net::UnixStream::connect(path);
        }
        #[allow(unreachable_patterns)]
        _ => {}
    }
}

#[cfg(target_os = "windows")]
fn wake_windows_pipe(pipe_name: &str) {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_PIPE_BUSY, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let wide = to_wide_null(pipe_name);
    for attempt in 0..2 {
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                FILE_SHARE_NONE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            drop(PipeHandle(h));
            return;
        }
        if attempt == 0 && unsafe { GetLastError() } == ERROR_PIPE_BUSY {
            unsafe {
                let _ = WaitNamedPipeW(wide.as_ptr(), 100);
            }
            continue;
        }
        return;
    }
}

/// 单实例启动结果。
pub enum AcquireOutcome {
    /// 首实例绑定成功，附带守卫与事件接收端。
    Primary {
        guard: SingleInstanceGuard,
        rx: mpsc::UnboundedReceiver<IpcEvent>,
        tx: mpsc::UnboundedSender<IpcEvent>,
    },
    /// 已有运行中实例：已将深链或唤醒消息转发并收到 ACK，新进程可直接退出。
    ForwardedToExisting,
}

/// 编码 IPC 帧（若超长返回 `None`）。
pub fn encode_ipc_frame(payload: Option<&str>) -> Option<Vec<u8>> {
    let bytes = payload.unwrap_or("").as_bytes();
    if bytes.len() > MAX_IPC_PAYLOAD_LEN {
        log::warn!(
            target: "app",
            "Dropping outgoing IPC deep-link payload ({} bytes > max {})",
            bytes.len(),
            MAX_IPC_PAYLOAD_LEN
        );
        return None;
    }
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    Some(frame)
}

/// 读取一帧 UTF-8 载荷；超限或非法 UTF-8 一律丢弃并记录日志。
fn read_ipc_frame<R: Read>(reader: &mut R) -> std::io::Result<Option<IpcEvent>> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_IPC_PAYLOAD_LEN {
        log::warn!(target: "app", "Dropping oversized IPC message ({len} bytes > max {MAX_IPC_PAYLOAD_LEN})");
        return Ok(None);
    }
    if len == 0 {
        return Ok(Some(IpcEvent::Wake));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    match String::from_utf8(payload) {
        Ok(s) => {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                Ok(Some(IpcEvent::Wake))
            } else {
                Ok(Some(IpcEvent::DeepLink(trimmed)))
            }
        }
        Err(_) => {
            log::warn!(target: "app", "Dropping non-UTF8 IPC message");
            Ok(None)
        }
    }
}

/// 在默认端点获取单实例锁或转发给已运行实例。
pub fn acquire_or_forward(
    data_dir: &Path,
    channel: &str,
    cli_deep_link: Option<&str>,
) -> std::io::Result<AcquireOutcome> {
    let endpoint = default_ipc_endpoint(data_dir, channel);
    acquire_or_forward_at(endpoint, cli_deep_link)
}

/// 在指定端点获取单实例锁或转发给已运行实例（供集成测试注入临时管道/Socket）。
pub fn acquire_or_forward_at(
    endpoint: IpcEndpoint,
    cli_deep_link: Option<&str>,
) -> std::io::Result<AcquireOutcome> {
    match endpoint {
        #[cfg(target_os = "windows")]
        IpcEndpoint::WindowsPipe(pipe_name) => {
            acquire_or_forward_windows_pipe(&pipe_name, cli_deep_link)
        }
        #[cfg(not(target_os = "windows"))]
        IpcEndpoint::WindowsPipe(_) => Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Named pipes only supported on Windows",
        )),
        #[cfg(unix)]
        IpcEndpoint::UnixSocket(path) => acquire_or_forward_unix_socket(&path, cli_deep_link),
        #[cfg(not(unix))]
        IpcEndpoint::UnixSocket(_) => Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Unix domain sockets only supported on Unix",
        )),
    }
}

/// 仅客户端转发辅助函数（用于集成测试显式模拟次实例发送消息与超长帧）。
pub fn forward_raw_bytes_at(endpoint: &IpcEndpoint, raw_frame: &[u8]) -> std::io::Result<bool> {
    match endpoint {
        #[cfg(target_os = "windows")]
        IpcEndpoint::WindowsPipe(pipe_name) => forward_frame_windows_pipe(pipe_name, raw_frame),
        #[cfg(unix)]
        IpcEndpoint::UnixSocket(path) => forward_frame_unix_socket(path, raw_frame),
        #[cfg(not(target_os = "windows"))]
        IpcEndpoint::WindowsPipe(_) => Ok(false),
        #[cfg(not(unix))]
        IpcEndpoint::UnixSocket(_) => Ok(false),
    }
}

#[cfg(unix)]
fn acquire_or_forward_unix_socket(
    sock_path: &Path,
    cli_deep_link: Option<&str>,
) -> std::io::Result<AcquireOutcome> {
    use std::os::unix::net::{UnixListener, UnixStream};

    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let listener = match UnixListener::bind(sock_path) {
        Ok(l) => l,
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            if UnixStream::connect(sock_path).is_ok() {
                if let Some(frame) = encode_ipc_frame(cli_deep_link) {
                    let _ = forward_frame_unix_socket(sock_path, &frame)?;
                }
                return Ok(AcquireOutcome::ForwardedToExisting);
            }
            // 连接失败视为陈旧 socket，清理后重新绑定
            let _ = std::fs::remove_file(sock_path);
            UnixListener::bind(sock_path)?
        }
        Err(err) => return Err(err),
    };

    let (tx, rx) = mpsc::unbounded_channel();
    let tx_srv = tx.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let join = std::thread::Builder::new()
        .name("yezi-ipc-unix".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                if stop_srv.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(CLIENT_ACK_TIMEOUT));
                let _ = stream.set_write_timeout(Some(CLIENT_ACK_TIMEOUT));
                if let Ok(Some(ev)) = read_ipc_frame(&mut stream) {
                    let _ = tx_srv.send(ev);
                }
                let _ = stream.write_all(ACK_BYTES);
                let _ = stream.flush();
            }
        })?;

    Ok(AcquireOutcome::Primary {
        guard: SingleInstanceGuard {
            stop,
            endpoint: IpcEndpoint::UnixSocket(sock_path.to_path_buf()),
            _join: Some(join),
        },
        rx,
        tx,
    })
}

#[cfg(unix)]
fn forward_frame_unix_socket(sock_path: &Path, raw_frame: &[u8]) -> std::io::Result<bool> {
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(sock_path)?;
    stream.set_read_timeout(Some(CLIENT_ACK_TIMEOUT))?;
    stream.set_write_timeout(Some(CLIENT_ACK_TIMEOUT))?;
    stream.write_all(raw_frame)?;
    stream.flush()?;
    let mut ack = [0u8; 32];
    let n = stream.read(&mut ack)?;
    Ok(&ack[..n] == ACK_BYTES)
}

/// 将 UTF-8 文本转为以 NUL 结尾的 UTF-16 宽字符串（Win32 `*W` API 入参）。
#[cfg(target_os = "windows")]
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(target_os = "windows")]
struct PipeHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
unsafe impl Send for PipeHandle {}

#[cfg(target_os = "windows")]
impl Drop for PipeHandle {
    fn drop(&mut self) {
        if self.0 != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn acquire_or_forward_windows_pipe(
    pipe_name: &str,
    cli_deep_link: Option<&str>,
) -> std::io::Result<AcquireOutcome> {
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_ACCESS_DENIED, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    let wide = to_wide_null(pipe_name);
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            2000,
            std::ptr::null(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        if code == ERROR_ACCESS_DENIED {
            if let Some(frame) = encode_ipc_frame(cli_deep_link) {
                let _ = forward_frame_windows_pipe(pipe_name, &frame)?;
            }
            return Ok(AcquireOutcome::ForwardedToExisting);
        }
        return Err(std::io::Error::from_raw_os_error(code as i32));
    }

    let (tx, rx) = mpsc::unbounded_channel();
    let tx_srv = tx.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let owned_handle = PipeHandle(handle);

    let join = std::thread::Builder::new()
        .name("yezi-ipc-pipe".to_string())
        .spawn(move || {
            let h = owned_handle.0;
            while !stop_srv.load(Ordering::SeqCst) {
                let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) };
                let ok = connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                if !ok {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                if stop_srv.load(Ordering::SeqCst) {
                    unsafe {
                        let _ = DisconnectNamedPipe(h);
                    }
                    break;
                }

                struct PipeStream(windows_sys::Win32::Foundation::HANDLE);
                impl Read for PipeStream {
                    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                        let mut read_bytes: u32 = 0;
                        let ok = unsafe {
                            ReadFile(
                                self.0,
                                buf.as_mut_ptr(),
                                buf.len() as u32,
                                &mut read_bytes,
                                std::ptr::null_mut(),
                            )
                        };
                        if ok == 0 {
                            let err = std::io::Error::last_os_error();
                            // ERROR_BROKEN_PIPE => EOF
                            if err.raw_os_error() == Some(109) {
                                return Ok(0);
                            }
                            return Err(err);
                        }
                        Ok(read_bytes as usize)
                    }
                }
                impl Write for PipeStream {
                    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                        let mut written: u32 = 0;
                        let ok = unsafe {
                            WriteFile(
                                self.0,
                                buf.as_ptr(),
                                buf.len() as u32,
                                &mut written,
                                std::ptr::null_mut(),
                            )
                        };
                        if ok == 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        Ok(written as usize)
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        unsafe {
                            let _ = FlushFileBuffers(self.0);
                        }
                        Ok(())
                    }
                }

                let mut stream = PipeStream(h);
                match read_ipc_frame(&mut stream) {
                    Ok(Some(ev)) => {
                        let _ = tx_srv.send(ev);
                        let _ = stream.write_all(ACK_BYTES);
                        let _ = stream.flush();
                    }
                    Ok(None) | Err(_) => {
                        // 超长或非法帧直接断开，不写/不刷 ACK，避免双方 Flush 互等
                    }
                }
                unsafe {
                    let _ = DisconnectNamedPipe(h);
                }
            }
            drop(owned_handle);
        })?;

    Ok(AcquireOutcome::Primary {
        guard: SingleInstanceGuard {
            stop,
            endpoint: IpcEndpoint::WindowsPipe(pipe_name.to_string()),
            _join: Some(join),
        },
        rx,
        tx,
    })
}

/// 客户端转发：连接、写帧、读 ACK 整体受 [`CLIENT_ACK_TIMEOUT`] 约束。
/// 同步命名管道的 `ReadFile`/`WriteFile` 无法设置超时，故放到辅助线程执行，主线程按截止时间等待；
/// 超时即返回 `TimedOut`（辅助线程随次实例进程退出回收）。
#[cfg(target_os = "windows")]
fn forward_frame_windows_pipe(pipe_name: &str, raw_frame: &[u8]) -> std::io::Result<bool> {
    let deadline = std::time::Instant::now() + CLIENT_ACK_TIMEOUT;
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let name = pipe_name.to_string();
    let frame = raw_frame.to_vec();
    std::thread::Builder::new()
        .name("yezi-ipc-forward".to_string())
        .spawn(move || {
            let _ = done_tx.send(forward_frame_windows_pipe_blocking(&name, &frame, deadline));
        })?;
    match done_rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        Ok(res) => res,
        Err(_) => {
            log::warn!(target: "app", "Timed out forwarding IPC frame to running instance");
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "single-instance IPC ACK timed out",
            ))
        }
    }
}

#[cfg(target_os = "windows")]
fn forward_frame_windows_pipe_blocking(
    pipe_name: &str,
    raw_frame: &[u8],
    deadline: std::time::Instant,
) -> std::io::Result<bool> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_PIPE_BUSY, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
        OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let wide = to_wide_null(pipe_name);

    let handle = loop {
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                FILE_SHARE_NONE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            break PipeHandle(h);
        }
        let code = unsafe { GetLastError() };
        if code == ERROR_PIPE_BUSY && std::time::Instant::now() < deadline {
            unsafe {
                let _ = WaitNamedPipeW(wide.as_ptr(), 250);
            }
            continue;
        }
        return Err(std::io::Error::from_raw_os_error(code as i32));
    };

    let mut offset = 0;
    while offset < raw_frame.len() {
        let mut written: u32 = 0;
        let ok = unsafe {
            WriteFile(
                handle.0,
                raw_frame[offset..].as_ptr(),
                (raw_frame.len() - offset) as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        offset += written as usize;
    }

    let mut ack = [0u8; 32];
    let mut read_bytes: u32 = 0;
    let ok = unsafe {
        ReadFile(
            handle.0,
            ack.as_mut_ptr(),
            ack.len() as u32,
            &mut read_bytes,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(109) {
            return Ok(false);
        }
        return Err(err);
    }
    Ok(&ack[..read_bytes as usize] == ACK_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_endpoint(tag: &str) -> IpcEndpoint {
        let uniq = format!(
            "yezi-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        #[cfg(target_os = "windows")]
        {
            IpcEndpoint::WindowsPipe(format!(r"\\.\pipe\{uniq}"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            IpcEndpoint::UnixSocket(std::env::temp_dir().join(format!("{uniq}.sock")))
        }
    }

    #[test]
    fn preview_and_stable_endpoints_are_distinct() {
        let preview = windows_pipe_name_for("com.yezi.app", "preview", "user-1");
        let stable = windows_pipe_name_for("com.yezi.app", "stable", "user-1");
        assert_ne!(preview, stable);
        assert!(preview.contains(".preview.single_instance."));
        assert!(!stable.contains(".preview."));

        let other_user = windows_pipe_name_for("com.yezi.app", "preview", "user-2");
        assert_ne!(preview, other_user);

        let dir_a = windows_pipe_name_for_dir(
            "com.yezi.app",
            "preview",
            "user-1",
            Path::new(r"C:\Temp\yezi-a"),
        );
        let dir_b = windows_pipe_name_for_dir(
            "com.yezi.app",
            "preview",
            "user-1",
            Path::new(r"C:\Temp\yezi-b"),
        );
        assert_ne!(dir_a, dir_b);

        let dir_preview = PathBuf::from("/tmp/com.yezi.app.preview");
        let dir_stable = PathBuf::from("/tmp/com.yezi.app");
        assert_ne!(
            unix_socket_path_for(&dir_preview),
            unix_socket_path_for(&dir_stable)
        );
    }

    #[test]
    fn dropping_guard_wakes_blocked_server_thread() {
        let ep = test_endpoint("wake");
        let AcquireOutcome::Primary { mut guard, .. } = acquire_or_forward_at(ep, None).unwrap()
        else {
            panic!("expected Primary");
        };
        let join = guard._join.take().expect("server thread");
        drop(guard);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !join.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            join.is_finished(),
            "server thread must exit after guard drop"
        );
        let _ = join.join();
    }

    #[test]
    fn secondary_forwards_deeplink_and_oversized_frame_is_dropped() {
        let ep = test_endpoint("fwd");
        let AcquireOutcome::Primary { .. } = (match acquire_or_forward_at(ep.clone(), None).unwrap()
        {
            AcquireOutcome::Primary { guard, mut rx, .. } => {
                // 1. 模拟次实例通过同一端点转发 yezi://app/owner/repo
                let second = acquire_or_forward_at(ep.clone(), Some("yezi://app/owner/repo"))
                    .expect("secondary forward");
                assert!(matches!(second, AcquireOutcome::ForwardedToExisting));

                // 200ms 内主实例应收到原样 URL
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                let ev = rt
                    .block_on(async {
                        tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
                    })
                    .expect("received within 200ms")
                    .expect("channel open");
                assert_eq!(ev, IpcEvent::DeepLink("yezi://app/owner/repo".to_string()));

                // 2. 超长消息帧应被服务端安全丢弃（不推送到 rx，且正常连接仍可用）
                let too_big = vec![b'a'; MAX_IPC_PAYLOAD_LEN + 100];
                let mut oversized_frame = Vec::with_capacity(4 + too_big.len());
                oversized_frame.extend_from_slice(&(too_big.len() as u32).to_be_bytes());
                oversized_frame.extend_from_slice(&too_big);
                let _ = forward_raw_bytes_at(&ep, &oversized_frame);
                assert!(rx.try_recv().is_err());

                AcquireOutcome::Primary {
                    guard,
                    rx,
                    tx: mpsc::unbounded_channel().0,
                }
            }
            other => other,
        }) else {
            panic!("expected Primary");
        };
        let _ = ep;
    }

    #[cfg(unix)]
    #[test]
    fn stale_unix_socket_is_cleaned_up_and_rebound() {
        use std::os::unix::net::UnixListener;
        let dir = tempfile::tempdir().unwrap();
        let sock = unix_socket_path_for(dir.path());
        // 创建一个绑定后立即丢弃监听器但保留文件的陈旧 socket 路径
        {
            let _l = UnixListener::bind(&sock).unwrap();
        }
        assert!(sock.exists());

        let outcome = acquire_or_forward_at(
            IpcEndpoint::UnixSocket(sock.clone()),
            Some("yezi://app/a/b"),
        )
        .unwrap();
        assert!(matches!(outcome, AcquireOutcome::Primary { .. }));
    }
}
