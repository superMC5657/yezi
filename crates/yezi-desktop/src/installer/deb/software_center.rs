//! Optional, read-only package details handoff. No use of a generic handler
//! that could reinterpret an apt URL as an automatic installation request.
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const TOOL: &str = "/usr/bin/gnome-software";

struct Session {
    env: Vec<(&'static str, std::ffi::OsString)>,
}

fn package_arg(pkg: &str) -> Option<String> {
    if pkg.len() < 2
        || pkg.len() > 100
        || !pkg.as_bytes()[0].is_ascii_alphanumeric()
        || !pkg
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.".contains(&b))
    {
        return None;
    }
    Some(format!("--details-pkg={pkg}"))
}

impl Session {
    fn detect() -> Option<Self> {
        let uid = rustix::process::geteuid().as_raw();
        if uid == 0 || super::system::trusted(TOOL, true).ok()?.mode() & 0o6000 != 0 {
            return None;
        }
        // Omitted when the distribution and command capability cannot be
        // independently established. Do not enumerate alternative binaries.
        let os = "/usr/lib/os-release";
        if super::system::trusted(os, false).ok()?.len() > 65536
            || !fs::read_to_string(os)
                .ok()?
                .lines()
                .any(|line| line == "ID=ubuntu")
        {
            return None;
        }
        let runtime = format!("/run/user/{uid}");
        let meta = fs::symlink_metadata(&runtime).ok()?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return None;
        }
        let owned_socket = |path: &Path| {
            fs::symlink_metadata(path)
                .ok()
                .is_some_and(|m| m.file_type().is_socket() && m.uid() == uid)
        };
        if !owned_socket(&Path::new(&runtime).join("bus")) {
            return None;
        }
        let mut env = vec![
            ("PATH", "/usr/bin:/bin".into()),
            ("LC_ALL", "C".into()),
            ("HOME", std::env::var_os("HOME")?),
            ("XDG_RUNTIME_DIR", runtime.clone().into()),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={runtime}/bus").into(),
            ),
        ];
        if let Some(wayland) = std::env::var("WAYLAND_DISPLAY").ok().filter(|s| {
            s.strip_prefix("wayland-")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                && owned_socket(&Path::new(&runtime).join(s))
        }) {
            env.push(("WAYLAND_DISPLAY", wayland.into()));
        } else {
            let x = std::env::var("DISPLAY").ok()?;
            let number = x.strip_prefix(':')?;
            if number.is_empty()
                || !number
                    .split('.')
                    .all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            env.push(("DISPLAY", x.into()));
            if let Some(file) =
                std::env::var_os("XAUTHORITY").filter(|path| Path::new(path).is_absolute())
            {
                env.push(("XAUTHORITY", file));
            }
        }
        Some(Self { env })
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(TOOL);
        cmd.current_dir("/")
            .env_clear()
            .envs(self.env.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }

    fn supported(&self) -> bool {
        super::system::bounded(self.command().arg("--help"))
            .ok()
            .is_some_and(|o| {
                o.code == Some(0)
                    && o.stdout
                        .split_whitespace()
                        .any(|value| value == "--details-pkg=PKGNAME")
            })
    }
}

pub(super) fn available() -> bool {
    Session::detect().is_some_and(|s| s.supported())
}

pub(super) fn open_exact(pkg: &str) -> Result<(), String> {
    let arg = package_arg(pkg).ok_or("缺少可核对的依赖名称")?;
    let mut cmd = Session::detect()
        .filter(|s| s.supported())
        .ok_or("未找到可信且支持包详情页的软件中心")?
        .command();
    request_details(cmd.arg(arg))
}

fn request_details(cmd: &mut Command) -> Result<(), String> {
    let mut child = cmd.spawn().map_err(|e| format!("无法打开软件中心：{e}"))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(350) {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err("软件中心未接受详情请求".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    // A newly started GUI may stay open. Reap without blocking installer work
    // or terminating the user's software center.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[test]
fn software_center_exact_details_request_has_no_install_arguments() {
    for bad in [
        "",
        "x",
        "-x",
        "--install=evil",
        "pkg:amd64",
        "foo bar",
        "tool
apt",
        "x/y",
    ] {
        assert!(package_arg(bad).is_none());
    }
    let mut receiver = Command::new("/usr/bin/printf");
    receiver
        .arg("%s")
        .arg(package_arg("ordinary-dependency").unwrap());
    assert_eq!(receiver.get_args().count(), 2);
    assert_eq!(
        receiver.output().unwrap().stdout,
        b"--details-pkg=ordinary-dependency"
    );
    assert!(request_details(&mut Command::new("/usr/bin/true")).is_ok());
    assert!(request_details(&mut Command::new("/usr/bin/false")).is_err());
}
