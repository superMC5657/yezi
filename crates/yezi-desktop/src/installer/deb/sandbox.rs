//! Compile-time test fixture. The only public constructor creates a disposable
//! root; there is no user-supplied package database, command, or authorization.
use super::{policy::*, system, Host};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[cfg(feature = "deb-fixture")]
tokio::task_local! {static ACTIVE: Arc<DebSandbox>;}
#[cfg(feature = "deb-fixture")]
pub(in crate::installer) fn active() -> Option<Arc<DebSandbox>> {
    ACTIVE.try_with(Clone::clone).ok()
}

const TOOLS: [&str; 4] = [DPKG, QUERY, APT, "/usr/bin/dpkg-deb"];
fn require_tools(exists: impl Fn(&str) -> bool) -> Result<(), String> {
    for tool in TOOLS {
        if !exists(tool) {
            return Err(format!(
                "Incomplete Debian test environment: missing {tool}"
            ));
        }
    }
    Ok(())
}
#[test]
fn required_tools_report_exact_missing_tool() {
    for tool in TOOLS {
        assert_eq!(
            require_tools(|p| p != tool).unwrap_err(),
            format!("Incomplete Debian test environment: missing {tool}")
        );
    }
}
pub struct DebSandbox {
    _temp: tempfile::TempDir,
    root: PathBuf,
    inventories: std::sync::atomic::AtomicUsize,
    entry_read_fault: std::sync::atomic::AtomicU8,
}

impl DebSandbox {
    #[cfg(feature = "deb-fixture")]
    pub fn current() -> Option<Arc<Self>> {
        active()
    }
    pub fn new() -> Result<Arc<Self>, String> {
        require_tools(|t| Path::new(t).is_file())?;
        let temp = tempfile::Builder::new()
            .prefix("yezi-deb-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        let root = temp
            .path()
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join("isolated-root");
        for dir in [
            "var/lib/dpkg/info",
            "var/lib/apt/lists/partial",
            "var/cache/apt/archives/partial",
            "var/log/apt",
            "etc/apt/apt.conf.d",
            "etc/apt/preferences.d",
            "etc/apt/sources.list.d",
            "home",
            "xdg",
            "work",
        ] {
            fs::create_dir_all(root.join(dir)).map_err(|e| e.to_string())?;
        }
        fs::write(root.join("var/lib/dpkg/status"), "Package: dpkg\nStatus: install ok installed\nArchitecture: all\nVersion: 1.0\nMaintainer: Fixture <fixture@example.invalid>\nDescription: Fixture\n\n").map_err(|e| e.to_string())?;
        fs::write(root.join("var/lib/dpkg/info/dpkg.list"), "/.\n").map_err(|e| e.to_string())?;
        // APT_CONFIG is read first. Redirect its configuration discovery before
        // APT takes commands from the host's apt.conf.d or reads package lists.
        fs::write(root.join("apt.conf"), format!("Dir \"{}/\";\nDir::Etc \"etc/apt\";\nDir::Etc::main \"/dev/null\";\nDir::Etc::sourcelist \"/dev/null\";\n", root.display())).map_err(|e| e.to_string())?;
        Ok(Arc::new(Self {
            _temp: temp,
            root,
            inventories: Default::default(),
            entry_read_fault: Default::default(),
        }))
    }
    #[cfg(feature = "deb-fixture")]
    pub fn inventory_reads(&self) -> usize {
        self.inventories.load(std::sync::atomic::Ordering::SeqCst)
    }
    #[cfg(feature = "deb-fixture")]
    pub fn set_entry_read_fault(&self, list: bool, owner: bool) {
        self.entry_read_fault.store(
            u8::from(list) | (u8::from(owner) << 1),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
    pub fn root_path(&self) -> &Path {
        &self.root
    }
    #[cfg(feature = "deb-fixture")]
    pub async fn scope<F: std::future::Future>(self: &Arc<Self>, f: F) -> F::Output {
        ACTIVE.scope(self.clone(), f).await
    }

    #[cfg(feature = "deb-fixture")]
    pub(in crate::installer) fn install_args(&self, path: &Path) -> crate::AppResult<Vec<String>> {
        let args = crate::installer::platform::linux::deb_install_argv(path);
        let mut v = vec![
            DPKG.to_owned(),
            "--force-not-root".into(),
            format!("--log={}/var/log/dpkg.log", self.root.display()),
        ];
        for arg in args.into_iter().skip(2) {
            v.push(match arg.as_str() {
                "--root=/" => format!("--root={}", self.root.display()),
                "--admindir=/var/lib/dpkg" => {
                    format!("--admindir={}/var/lib/dpkg", self.root.display())
                }
                _ => arg,
            });
        }
        if !v.contains(&format!("--root={}", self.root.display()))
            || !v.contains(&format!("--admindir={}/var/lib/dpkg", self.root.display()))
        {
            return Err("isolated dpkg root missing".into());
        }
        Ok(v)
    }
}

pub(super) fn query_command(root: &Path, tool: &str, args: &[&str]) -> Result<Command, String> {
    if !root.is_absolute()
        || !root.ends_with("isolated-root")
        || root.canonicalize().ok().as_deref() != Some(root)
        || !root.join("var/lib/dpkg/status").is_file()
    {
        return Err("invalid test root".into());
    }
    let mut cmd = system::command(tool);
    cmd.current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("xdg"));
    match tool {
        QUERY => {
            cmd.arg(format!("--admindir={}/var/lib/dpkg", root.display()));
        }
        DPKG if args == ["--print-architecture"]
            || args == ["--print-foreign-architectures"]
            || args.first() == Some(&"--compare-versions") =>
        {
            cmd.arg(format!("--admindir={}/var/lib/dpkg", root.display()));
        }
        "/usr/bin/dpkg-deb" if args.first() == Some(&"-f") => {}
        APT if args.starts_with(&["-s", "-qq"]) => {
            if !args.contains(&"RootDir=")
                || args
                    .iter()
                    .any(|s| s.starts_with("RootDir=") && *s != "RootDir=")
            {
                return Err("unsafe APT root prefix in isolated simulation".into());
            }
            if !root.join("apt.conf").is_file() {
                return Err("isolated APT configuration missing".into());
            }
            cmd.env("APT_CONFIG", root.join("apt.conf"));
        }
        _ => return Err("unsupported sandbox query".into()),
    }
    for a in args {
        if tool == APT && *a == "Dir::State::status=/var/lib/dpkg/status" {
            cmd.arg(format!(
                "Dir::State::status={}/var/lib/dpkg/status",
                root.display()
            ));
        } else {
            cmd.arg(a);
        }
    }
    Ok(cmd)
}

impl System for DebSandbox {
    fn configuration(&self) -> Result<String, String> {
        Ok(String::new())
    }
    fn query(&self, tool: &str, args: &[&str]) -> Result<String, String> {
        let result = self.output(tool, args)?;
        if result.code != Some(0) || !result.stderr.is_empty() {
            Err(format!("{}: {}", tool, result.stderr))
        } else {
            Ok(result.stdout)
        }
    }
    fn stamp(&self, path: &str) -> Result<String, String> {
        system::file_stamp(
            &self.root,
            fs::metadata(&self.root).map_err(|_| MANUAL)?.uid(),
            path,
        )
    }
    fn desktop(&self, path: &str) -> Result<String, String> {
        self.stamp(path)?;
        fs::read_to_string(self.root.join(path.trim_start_matches('/'))).map_err(|e| e.to_string())
    }
}
impl Host for DebSandbox {
    fn root(&self) -> &Path {
        &self.root
    }
    fn output(&self, tool: &str, args: &[&str]) -> Result<system::QueryOutput, String> {
        if tool == QUERY
            && args
                == [
                    "-W",
                    "-f=${Package}|${Architecture}|${Version}|${db:Status-Status}\n",
                ]
        {
            self.inventories
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        if tool == QUERY {
            let fault = self
                .entry_read_fault
                .load(std::sync::atomic::Ordering::SeqCst);
            if matches!(args.first(), Some(&"-L")) && fault & 1 != 0
                || matches!(args.first(), Some(&"-S")) && fault & 2 != 0
            {
                return Err("temporary private dpkg query failure".into());
            }
        }
        system::bounded(&mut query_command(&self.root, tool, args)?)
    }
    fn authorize(&self, args: &[String]) -> Result<i32, String> {
        let root = &self.root;
        let r = super::transaction::perform(self, args, |pkg, purge| {
            let status = system::command(DPKG)
                .current_dir(root)
                .env("HOME", root.join("home"))
                .arg(format!("--root={}", root.display()))
                .arg(format!("--admindir={}/var/lib/dpkg", root.display()))
                .arg(format!("--log={}/var/log/dpkg.log", root.display()))
                .args([
                    "--force-not-root",
                    if purge { "--purge" } else { "--remove" },
                    "--",
                    pkg,
                ])
                .status()
                .map_err(|_| NOT_STARTED)?;
            Ok(status.success())
        });
        Ok(r.err().unwrap_or(0))
    }
}
