//! The desktop and the privileged helper compile this same read-only policy.
//! Discovery hints, including scanner-parsed command lines, are not evidence.
use sha2::{Digest, Sha256};

pub const QUERY: &str = "/usr/bin/dpkg-query";
pub const DPKG: &str = "/usr/bin/dpkg";
pub const APT: &str = "/usr/bin/apt-get";
pub const STATUS: &str = "/var/lib/dpkg/status";
pub const MANUAL: &str = "无法核实软件包归属，请使用原包管理器或「取消纳管」";
const INVALID: &str = "无法唯一确认 deb 软件包归属";
const STATE: &str = "拒绝卸载受保护或状态异常的软件包";
const INFO: &str = "-f=${Package}|${Architecture}|${Version}|${Status}|${Essential}|${Protected}|${Priority}|${Provides}";
const DEPS: &str =
    "-f=${Package}\t${Architecture}\t${db:Status-Status}\t${Pre-Depends}\t${Depends}\n";

pub trait System: Send + Sync {
    fn configuration(&self) -> Result<String, String>;
    fn query(&self, tool: &str, args: &[&str]) -> Result<String, String>;
    fn stamp(&self, path: &str) -> Result<String, String>;
    fn desktop(&self, path: &str) -> Result<String, String>;
}

pub fn hash(data: &str) -> String {
    hex::encode(Sha256::digest(data))
}

fn alnum(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}
fn arch(s: &str) -> bool {
    !matches!(s, "" | "any" | "native") && s.len() <= 64 && s.bytes().all(|b| alnum(b) || b == b'-')
}
pub fn valid(pkg: &str, version: &str) -> bool {
    let Some((name, architecture)) = pkg.split_once(':') else {
        return false;
    };
    name.len() >= 2
        && name.len() <= 255
        && alnum(name.as_bytes()[0])
        && name.bytes().all(|b| alnum(b) || b"+.-".contains(&b))
        && arch(architecture)
        && !version.is_empty()
        && version.len() <= 256
        && version.as_bytes()[0].is_ascii_digit()
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+~:-".contains(&b))
}

pub(super) fn owner(sys: &dyn System, path: &str) -> Result<String, String> {
    let output = sys.query(QUERY, &["-S", "--", path])?;
    let (pkg, file) = output
        .strip_suffix('\n')
        .unwrap_or(&output)
        .split_once(": ")
        .ok_or(INVALID)?;
    if file != path
        || !valid(
            &if pkg.contains(':') {
                pkg.into()
            } else {
                format!("{pkg}:all")
            },
            "0",
        )
    {
        return Err(INVALID.into());
    }
    Ok(pkg.to_owned())
}

pub struct Package {
    pub id: String,
    pub version: String,
    pub file: String,
    pub receipt: String,
    provides: String,
}

pub fn identify(sys: &dyn System, path: &str) -> Result<Package, String> {
    if ![
        "/usr/bin/",
        "/usr/sbin/",
        "/usr/local/sbin/",
        "/sbin/",
        "/bin/",
        "/usr/lib/",
        "/usr/libexec/",
        "/usr/games/",
        "/usr/local/bin/",
        "/opt/",
    ]
    .iter()
    .any(|root| path.starts_with(root))
        || path
            .split('/')
            .skip(1)
            .any(|s| matches!(s, "" | "." | ".."))
        || path.to_ascii_lowercase().ends_with(".appimage")
        || path.contains(['*', '?', '[', ']', '\\'])
        || path.chars().any(char::is_control)
    {
        return Err(MANUAL.into());
    }
    let source = owner(sys, path)?;
    let raw = sys.query(QUERY, &["-W", INFO, "--", &source])?;
    let fields = raw.split('|').collect::<Vec<_>>();
    let [name, architecture, version, "install ok installed", "" | "no", "" | "no", "" | "optional" | "extra" | "standard", provides] =
        fields.as_slice()
    else {
        return Err(STATE.into());
    };
    let id = format!("{name}:{architecture}");
    if !valid(&id, version) || (source != id && source != *name) || provides.contains(['\n', '\r'])
    {
        return Err(INVALID.into());
    }
    let file = sys.stamp(path)?;
    let receipt = format!("{name}|{architecture}|{version}");
    Ok(Package {
        id,
        version: version.to_string(),
        file,
        receipt,
        provides: provides.to_string(),
    })
}

fn dependency(item: &str) -> &str {
    let s = item.split_whitespace().next().unwrap_or("");
    s.split(':').next().unwrap_or("")
}

fn dependencies(sys: &dyn System, p: &Package) -> Result<String, String> {
    let list = sys.query(QUERY, &["-W", DEPS])?;
    let provided = p
        .provides
        .split(',')
        .map(dependency)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>();
    let mut matches = 0;
    for line in list.lines() {
        let mut row = line.split('\t');
        let (Some(name), Some(arch), Some(status), Some(pre), Some(dep), None) = (
            row.next(),
            row.next(),
            row.next(),
            row.next(),
            row.next(),
            row.next(),
        ) else {
            return Err(STATE.into());
        };
        if format!("{name}:{arch}") == p.id && status == "installed" {
            matches += 1;
            continue;
        }
        if matches!(status, "not-installed" | "config-files") {
            continue;
        }
        if status != "installed" {
            return Err(STATE.into());
        }
        if [pre, dep]
            .into_iter()
            .flat_map(|s| s.split([',', '|']))
            .map(dependency)
            .any(|v| v == p.id.split(':').next().unwrap() || provided.contains(&v))
        {
            return Err("其他安装包依赖此包，请使用系统包管理器".into());
        }
    }
    if matches != 1 {
        return Err(STATE.into());
    }
    Ok(hash(&list))
}

fn check_plan(plan: &str, p: &Package, native: &str, purge: bool) -> Result<(), String> {
    let (name, a) = p.id.split_once(':').ok_or(INVALID)?;
    let action = if purge { "Purg" } else { "Remv" };
    let line = plan.strip_suffix('\n').unwrap_or(plan);
    if line == format!("{action} {} [{}]", p.id, p.version)
        || ((a == native || a == "all") && line == format!("{action} {name} [{}]", p.version))
    {
        return Ok(());
    }
    Err("APT 计划不明确或涉及其他变更，请使用系统包管理器".into())
}

fn desktop_entry(data: &str, path: &str) -> Result<(String, bool), String> {
    let mut main = false;
    let mut seen = false;
    let mut fields = std::collections::HashMap::new();
    for line in data.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
            if main && seen {
                return Err(INVALID.into());
            }
            seen |= main;
        } else if main && !line.is_empty() && !line.starts_with('#') {
            let (key, value) = line.split_once('=').ok_or(INVALID)?;
            if fields.insert(key.trim(), value.trim()).is_some() {
                return Err(INVALID.into());
            }
        }
    }
    let name = fields.get("Name").ok_or(INVALID)?.to_string();
    if name.is_empty() || name.len() > 160 || name.chars().any(char::is_control) {
        return Err(INVALID.into());
    }
    let bin = path.rsplit('/').next().unwrap_or("");
    let lower = bin.to_ascii_lowercase();
    let shared = [
        "wine",
        "java",
        "env",
        "mono",
        "sh",
        "bash",
        "dash",
        "zsh",
        "node",
        "electron",
        "perl",
        "wineboot",
        "wineserver",
        "wineconsole",
        "winecfg",
        "javaws",
        "javaw",
        "nodejs",
        "pythonw",
        "ruby",
        "php",
        "snap",
        "flatpak",
        "xdg-open",
        "gio",
        "python",
        "pypy",
        "lua",
        "busybox",
    ];
    let matches =
        |target: &str| target == path || (target == bin && path == format!("/usr/bin/{bin}"));
    let mut exec = fields
        .get("Exec")
        .copied()
        .unwrap_or("")
        .split_ascii_whitespace();
    let direct = fields.get("Type") == Some(&"Application")
        && ["Hidden", "NoDisplay", "DBusActivatable"]
            .iter()
            .all(|key| fields.get(key).is_none_or(|v| *v == "false"))
        && !shared.iter().any(|prefix| {
            lower.strip_prefix(prefix).is_some_and(|s| {
                s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit() || ".-_".contains(c))
            })
        })
        && exec.next().is_some_and(matches)
        && matches!(exec.next(), None | Some("%u" | "%U" | "%f" | "%F"))
        && exec.next().is_none()
        && fields.get("TryExec").is_none_or(|v| matches(v));
    Ok((name, direct))
}

pub struct Plan {
    pub package: Package,
    pub label: String,
    pub proof: String,
}

pub fn inspect(sys: &dyn System, path: &str, purge: bool) -> Result<(Plan, Vec<String>), String> {
    let config = sys.configuration()?;
    for line in config
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        let key = line.split(['=', ' ', '\t']).next().ok_or(STATE)?;
        // Any root override, hook or force option changes the verified operation.
        if !matches!(key, "no-debsig" | "log" | "path-include" | "path-exclude") {
            return Err("当前 dpkg 配置需要使用系统包管理器".into());
        }
    }
    let before = sys.stamp(STATUS)?;
    let p = identify(sys, path)?;
    let raw = sys.query(QUERY, &["-L", "--", &p.id])?;
    if raw.lines().filter(|v| *v == path).count() != 1 {
        return Err(INVALID.into());
    }
    let mut entries = Vec::new();
    let mut direct = Vec::new();
    let mut detail = Vec::new();
    for file in raw
        .lines()
        .filter(|s| s.starts_with("/usr/share/applications/") && s.ends_with(".desktop"))
    {
        if entries.len() >= 16
            || file["/usr/share/applications/".len()..].contains('/')
            || file.contains(['*', '?', '[', ']', '\\'])
            || file.chars().any(char::is_control)
        {
            return Err(INVALID.into());
        }
        let source = owner(sys, file)?;
        if source != p.id && source != p.id.split(':').next().unwrap() {
            return Err(INVALID.into());
        }
        let stamp = sys.stamp(file)?;
        let data = sys.desktop(file)?;
        let (name, matched) = desktop_entry(&data, path)?;
        if entries
            .iter()
            .any(|n: &String| n.eq_ignore_ascii_case(&name))
        {
            return Err(INVALID.into());
        }
        if matched {
            direct.push(name.clone())
        }
        entries.push(name);
        detail.push((stamp, hash(&data)));
    }
    let deps = dependencies(sys, &p)?;
    let native = sys.query(DPKG, &["--print-architecture"])?;
    let native = native.trim_end();
    if !arch(native) || native == "all" {
        return Err(INVALID.into());
    }
    let action = if purge { "purge" } else { "remove" };
    let simulation = sys.query(
        APT,
        &[
            "-s",
            "-qq",
            "-o",
            "APT::Get::Show-User-Simulation-Note=false",
            "-o",
            // APT prefixes even empty cache paths when RootDir is "/".
            // Explicitly clear the prefix: the status and dpkg paths below
            // remain absolute and an intentionally disabled cache stays empty.
            "RootDir=",
            "-o",
            "Dir::State::status=/var/lib/dpkg/status",
            // An immediate second update may have the same status size and
            // mtime (seconds). Simulate against the live database, not pkgcache.
            "-o",
            "Dir::Cache::pkgcache=",
            "-o",
            "Dir::Cache::srcpkgcache=",
            "-o",
            "Dir::Bin::dpkg=/usr/bin/dpkg",
            action,
            "--",
            &p.id,
        ],
    )?;
    check_plan(&simulation, &p, native, purge)?;
    if sys.stamp(STATUS)? != before || sys.stamp(path)? != p.file || sys.configuration()? != config
    {
        return Err(STATE.into());
    }
    let proof = hash(
        &serde_json::to_string(&(
            action,
            hash(&config),
            &p.receipt,
            path,
            &p.file,
            before,
            hash(&raw),
            detail,
            deps,
        ))
        .map_err(|e| e.to_string())?,
    );
    let mut label = format!("{} {}", p.id, p.version);
    if !entries.is_empty() {
        label.push_str(&format!(" · {}", entries.join("、")))
    }
    Ok((
        Plan {
            package: p,
            label,
            proof,
        },
        direct,
    ))
}

pub const POST: &str = "-f=${Package}\t${Architecture}\t${Status}\n";

pub fn verify(sys: &dyn System, pkg: &str, purge: bool) -> Result<(), String> {
    const PARTIAL: &str = "无法确认软件包卸载结果，请在系统包管理器核对";
    let list = sys.query(QUERY, &["-W", POST]).map_err(|_| PARTIAL)?;
    let mut sentinel = false;
    let mut found = false;
    if !list.ends_with('\n') {
        return Err(PARTIAL.into());
    }
    for line in list.lines() {
        let fields = line.split('\t').collect::<Vec<_>>();
        let [name, architecture, status] = fields.as_slice() else {
            return Err(PARTIAL.into());
        };
        if name.is_empty() || !arch(architecture) || status.split_whitespace().count() != 3 {
            return Err(PARTIAL.into());
        }
        sentinel |= *name == "dpkg" && *status == "install ok installed";
        if format!("{name}:{architecture}") == pkg {
            if found
                || !(*status == "purge ok not-installed"
                    || *status == "unknown ok not-installed"
                    || (!purge && *status == "deinstall ok config-files"))
            {
                return Err(PARTIAL.into());
            }
            found = true;
        }
    }
    if !sentinel {
        return Err(PARTIAL.into());
    }
    Ok(())
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub const STALE: i32 = 41;
pub const BUSY: i32 = 42;
pub const LEGACY_FAILED: i32 = 43;
pub const PARTIAL: i32 = 44;
pub const NOT_STARTED: i32 = 45;
pub const EXPIRY: u64 = 120;
