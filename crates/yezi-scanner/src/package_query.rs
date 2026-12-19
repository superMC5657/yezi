//! Package-manager probes read only the host database and are bounded in time and output.
use std::{
    io::{self, Read},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const MAX_OUTPUT: usize = 16 * 1024 * 1024;

pub(crate) fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.current_dir("/")
        .env_clear()
        .env("LC_ALL", "C")
        .env("HOME", "/nonexistent")
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin");
    cmd
}

pub(crate) fn output(cmd: &mut Command, limit: Duration) -> io::Result<(ExitStatus, Vec<u8>)> {
    let deadline = Instant::now() + limit;
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("requested stdout pipe");
    let (send, recv) = mpsc::channel();
    let reader = std::thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take((MAX_OUTPUT + 1) as u64).read_to_end(&mut bytes);
        let _ = send.send(read.and_then(|_| {
            if bytes.len() > MAX_OUTPUT {
                Err(io::Error::other("oversized package query"))
            } else {
                Ok(bytes)
            }
        }));
    });
    if let Err(err) = reader {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = recv
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| {
                        io::Error::new(io::ErrorKind::TimedOut, "package output did not finish")
                    })??;
                return Ok((status, bytes));
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "package query timed out")
                }));
            }
        }
    }
}
pub(crate) fn run(cmd: &mut Command) -> io::Result<(ExitStatus, Vec<u8>)> {
    output(cmd, Duration::from_secs(5))
}

#[test]
fn times_out_and_reaps_stuck_program() {
    let start = Instant::now();
    let err = output(command("/bin/sleep").arg("5"), Duration::from_millis(30)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(2));
}
