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
    trusted_at(Path::new("/"), 0, path, executable)
}
fn trusted_at(
    root: &Path,
    owner: u32,
    path: &str,
    executable: bool,
) -> Result<fs::Metadata, String> {
    let relative = Path::new(path).strip_prefix("/").map_err(|_| MANUAL)?;
    if !relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(MANUAL.into());
    }
    let leaf = root.join(relative);
    for parent in leaf.ancestors().skip(1).take_while(|p| p.starts_with(root)) {
        let m = fs::symlink_metadata(parent).map_err(|_| MANUAL)?;
        if !m.is_dir() || m.uid() != owner || m.mode() & 0o022 != 0 {
            return Err(MANUAL.into());
        }
    }
    let m = fs::symlink_metadata(leaf).map_err(|_| MANUAL)?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != owner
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

#[derive(Clone)]
pub struct QueryOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub(super) fn bounded(cmd: &mut Command) -> Result<QueryOutput, String> {
    const LIMIT: usize = 16 * 1024 * 1024;
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| MANUAL)?;
    let start = Instant::now();
    let result = (|| {
        let mut stdout = child.stdout.take().ok_or(MANUAL)?;
        let mut stderr = child.stderr.take().ok_or(MANUAL)?;
        fcntl_setfl(&stdout, OFlags::NONBLOCK).map_err(|_| MANUAL)?;
        fcntl_setfl(&stderr, OFlags::NONBLOCK).map_err(|_| MANUAL)?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut buf = [0; 16384];
        let mut next = |pipe: &mut dyn Read, data: &mut Vec<u8>| match pipe.read(&mut buf) {
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                Ok((n == 0, n > 0))
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok((false, false)),
            Err(_) => Err(MANUAL.to_owned()),
        };
        loop {
            if start.elapsed() > Duration::from_secs(20) {
                return Err("软件包查询超时".into());
            }
            let (out_eof, read_out) = next(&mut stdout, &mut out)?;
            let (err_eof, read_err) = next(&mut stderr, &mut err)?;
            if out.len() + err.len() > LIMIT {
                return Err("软件包查询输出超限".into());
            }
            if out_eof && err_eof {
                if let Some(exit) = child.try_wait().map_err(|_| MANUAL)? {
                    return Ok(QueryOutput {
                        code: exit.code(),
                        stdout: String::from_utf8(out).map_err(|_| MANUAL)?,
                        stderr: String::from_utf8(err).map_err(|_| MANUAL)?,
                    });
                }
            }
            if !read_out && !read_err {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub fn query_output(tool: &str, args: &[&str]) -> Result<QueryOutput, String> {
    trusted(tool, true).map_err(|_| format!("系统工具不可用：{tool}。{MANUAL}"))?;
    let mut cmd = command(tool);
    if tool == super::policy::QUERY {
        cmd.arg("--admindir=/var/lib/dpkg");
    }
    bounded(cmd.args(args))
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
        let result = query_output(tool, args)?;
        if result.code != Some(0) || !result.stderr.is_empty() {
            return Err(MANUAL.into());
        }
        Ok(result.stdout)
    }
    fn stamp(&self, path: &str) -> Result<String, String> {
        file_stamp(Path::new("/"), 0, path)
    }
    fn desktop(&self, path: &str) -> Result<String, String> {
        if trusted(path, false)?.len() > 256 * 1024 {
            return Err(MANUAL.into());
        }
        fs::read_to_string(path).map_err(|_| MANUAL.into())
    }
}

/// The privileged helper always supplies the real root and uid zero. The
/// fixture uses the same file-identity algorithm on its own disposable tree.
pub(super) fn file_stamp(root: &Path, owner: u32, path: &str) -> Result<String, String> {
    // Only the distribution's exact, root-owned merged-/usr parent alias
    // is special. Do not canonicalize arbitrary links or the leaf.
    let alternate = [("/bin", "/usr/bin"), ("/sbin", "/usr/sbin")]
        .into_iter()
        .find_map(|(from, to)| {
            let relative = Path::new(path).strip_prefix(from).ok()?;
            if !relative
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
            {
                return None;
            }
            let m = fs::symlink_metadata(root.join(from.trim_start_matches('/'))).ok()?;
            if !m.is_symlink() || m.uid() != owner {
                return None;
            }
            let link = fs::read_link(root.join(from.trim_start_matches('/'))).ok()?;
            if link != Path::new(to) && link != Path::new(to.trim_start_matches('/')) {
                return None;
            }
            Some(Path::new(to).join(relative))
        });
    let m = trusted_at(
        root,
        owner,
        alternate.as_ref().and_then(|p| p.to_str()).unwrap_or(path),
        path != STATUS && !path.ends_with(".desktop"),
    )?;
    Ok(format!(
        "{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.ctime(),
        m.ctime_nsec(),
        m.len()
    ))
}
