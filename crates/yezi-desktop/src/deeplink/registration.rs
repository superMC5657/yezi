use super::{ProtocolAction, ReleaseChannel};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use yezi_model::path_utils::{is_windows_network_path, shared_dir_key, strip_verbatim_drive_str};

#[cfg(windows)]
pub(super) mod windows;

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum Change {
    Assign(PathBuf),
    RepairMarker,
    Remove,
}

trait Registry {
    fn command(&self, user_only: bool) -> io::Result<Option<String>>;
    fn has_marker(&self) -> io::Result<bool>;
    fn installed(&self, channel: ReleaseChannel) -> io::Result<Option<PathBuf>>;
    fn apply(&self, change: Change) -> io::Result<()>;
}

fn binary_channel(name: &str) -> Option<ReleaseChannel> {
    match name.to_ascii_lowercase().as_str() {
        "yezi.exe" | "yezi-gpui.exe" => Some(ReleaseChannel::Stable),
        "yezi-gpui-preview.exe" => Some(ReleaseChannel::Preview),
        _ => None,
    }
}

// 只识别 YeZi 写入的带引号命令，保留自定义启动器和附加参数。
fn command_path(command: &str) -> Option<&Path> {
    let exe = command.strip_prefix('"')?.strip_suffix(r#"" "%1""#)?;
    let path = Path::new(strip_verbatim_drive_str(exe));
    (path.is_absolute() && !exe.contains('"') && !is_windows_network_path(exe)).then_some(path)
}

fn same_exe(a: &Path, b: &Path) -> bool {
    shared_dir_key(a, true) == shared_dir_key(b, true)
}

fn is_file(path: &Path) -> io::Result<bool> {
    match path.metadata() {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn decide(
    registry: &impl Registry,
    channel: ReleaseChannel,
    exe: &Path,
    action: ProtocolAction,
) -> io::Result<Option<Change>> {
    let uninstall = action == ProtocolAction::Uninstall;
    let command = registry.command(uninstall)?.unwrap_or_default();
    let command = command.trim();
    let target = command_path(command);

    if uninstall {
        // 只移交当前用户仍指向本程序的关联，不删除机器级或已改派的命令。
        if !target.is_some_and(|path| same_exe(path, exe)) {
            return Ok(None);
        }
        let other = match channel {
            ReleaseChannel::Stable => ReleaseChannel::Preview,
            ReleaseChannel::Preview => ReleaseChannel::Stable,
        };
        return Ok(Some(match registry.installed(other)? {
            Some(path) if is_file(&path)? => Change::Assign(path),
            _ => Change::Remove,
        }));
    }

    let assign = || Some(Change::Assign(exe.to_owned()));
    if command.is_empty() {
        return Ok(assign());
    }
    let Some(path) = target else {
        return Ok(None);
    };
    if !same_exe(path, exe) {
        let Some(owner) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(binary_channel)
        else {
            return Ok(None);
        };
        if !is_file(path)? || (channel.is_stable() && owner.is_preview()) {
            return Ok(assign());
        }
        // 未打包的预览版也叫 yezi-gpui.exe。以正式版安装记录消除同名歧义。
        if channel.is_stable()
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("yezi-gpui.exe"))
            && registry
                .installed(channel)?
                .is_some_and(|installed| same_exe(&installed, exe))
        {
            return Ok(assign());
        }
        // 旧开发构建可能仍在 target/debug 下。允许用户将正式版安装到同名目录。
        if path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.eq_ignore_ascii_case("debug"))
            && !registry
                .installed(owner)?
                .is_some_and(|installed| same_exe(&installed, path))
        {
            return Ok(assign());
        }
    }
    Ok((!registry.has_marker()?).then_some(Change::RepairMarker))
}

/// 通道的单实例锁彼此独立。协议锁覆盖从读取合并视图到提交变更的全过程。
fn reconcile(
    lock_dir: &Path,
    registry: &impl Registry,
    channel: ReleaseChannel,
    exe: &Path,
    action: ProtocolAction,
) -> io::Result<bool> {
    let lock = crate::installer::coordination::open_lock(lock_dir, "yezi-protocol")?;
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
            Err(std::fs::TryLockError::WouldBlock) => {
                if start.elapsed() >= Duration::from_secs(5) {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    let Some(change) = decide(registry, channel, exe, action)? else {
        return Ok(false);
    };
    registry.apply(change)?;
    Ok(true)
}
