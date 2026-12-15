use super::policy::{System, MANUAL, STATUS};
use rustix::fs::{fcntl_setfl, OFlags};
use std::{
    fs,
    io::{ErrorKind, Read},
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub struct Native;

pub fn trusted(path: &str, executable: bool) -> Result<fs::Metadata, String> {
    let leaf = Path::new(path);
    for parent in leaf.ancestors().skip(1) {
        let m = fs::symlink_metadata(parent).map_err(|_| MANUAL)?;
        if !m.is_dir() || m.uid() != 0 || m.mode() & 0o022 != 0 {
            return Err(MANUAL.into());
        }
    }
    let m = fs::symlink_metadata(path).map_err(|_| MANUAL)?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != 0
        || m.mode() & 0o022 != 0
        || (executable && m.mode() & 0o111 == 0)
    {
        return Err(MANUAL.into());
    }
    Ok(m)
}

pub fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.current_dir("/")
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .env("HOME", "/nonexistent")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn bounded(cmd: &mut Command) -> Result<String, String> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| MANUAL)?;
    let start = Instant::now();
    let mut data = Vec::new();
    let result = (|| -> Result<(), String> {
        let mut stdout = child.stdout.take().ok_or(MANUAL)?;
        let mut stderr = child.stderr.take().ok_or(MANUAL)?;
        fcntl_setfl(&stdout, OFlags::NONBLOCK).map_err(|_| MANUAL)?;
        fcntl_setfl(&stderr, OFlags::NONBLOCK).map_err(|_| MANUAL)?;
        loop {
            let mut buf = [0u8; 16384];
            if start.elapsed() > Duration::from_secs(20) {
                return Err("软件包查询超时".into());
            }
            match stderr.read(&mut buf[..1]) {
                Ok(0) => (),
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                _ => return Err("软件包查询出现警告或错误，请使用系统包管理器".into()),
            }
            match stdout.read(&mut buf) {
                Ok(0) => {
                    if let Some(exit) = child.try_wait().map_err(|_| MANUAL)? {
                        if !exit.success() || stderr.read(&mut buf[..1]).ok() != Some(0) {
                            return Err(MANUAL.into());
                        }
                        return Ok(());
                    }
                }
                Ok(n) => {
                    if (data.len() + n) as u64 > LIMIT {
                        return Err("软件包查询输出超限".into());
                    }
                    data.extend_from_slice(&buf[..n]);
                    continue;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(_) => return Err(MANUAL.into()),
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    })();
    if let Err(e) = result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    String::from_utf8(data).map_err(|_| MANUAL.to_string())
}

impl System for Native {
    fn configuration(&self) -> Result<String, String> {
        let dir = Path::new("/etc/dpkg/dpkg.cfg.d");
        let mut files = vec![Path::new("/etc/dpkg/dpkg.cfg").to_owned()];
        if dir.try_exists().map_err(|_| MANUAL)? {
            let meta = fs::symlink_metadata(dir).map_err(|_| MANUAL)?;
            if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
                return Err(MANUAL.into());
            }
            for file in fs::read_dir(dir).map_err(|_| MANUAL)? {
                if files.len() > 64 {
                    return Err(MANUAL.into());
                }
                files.push(file.map_err(|_| MANUAL)?.path());
            }
        }
        files.sort();
        let mut config = String::new();
        for path in files {
            if trusted(path.to_str().ok_or(MANUAL)?, false)?.len() > 64 * 1024 {
                return Err(MANUAL.into());
            }
            config.push_str(&fs::read_to_string(path).map_err(|_| MANUAL)?);
            config.push('\n');
        }
        Ok(config)
    }
    fn query(&self, tool: &str, args: &[&str]) -> Result<String, String> {
        trusted(tool, true).map_err(|_| format!("系统工具不可用：{tool}。{MANUAL}"))?;
        let mut cmd = command(tool);
        if tool == super::policy::QUERY {
            cmd.arg("--admindir=/var/lib/dpkg");
        }
        bounded(cmd.args(args))
    }
    fn stamp(&self, path: &str) -> Result<String, String> {
        let m = trusted(path, path != STATUS && !path.ends_with(".desktop"))?;
        Ok(format!(
            "{}:{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            m.ctime(),
            m.ctime_nsec(),
            m.len()
        ))
    }
    fn desktop(&self, path: &str) -> Result<String, String> {
        if trusted(path, false)?.len() > 256 * 1024 {
            return Err(MANUAL.into());
        }
        fs::read_to_string(path).map_err(|_| MANUAL.into())
    }
}
