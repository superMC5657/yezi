//! dpkg only removes the confirmed package and refuses reverse dependencies.
//! apt-get is used for a read-only preview.
#[cfg(target_os = "linux")]
use std::process::Command;

#[cfg(target_os = "linux")]
fn query(tool: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(tool)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("{tool}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tool}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn owner(output: &str, path: &str) -> Result<String, String> {
    let invalid = "无法唯一确认 deb 软件包归属";
    let (pkg, file) = output.trim_end().split_once(": ").ok_or(invalid)?;
    let (name, arch) = pkg.split_once(':').unwrap_or((pkg, "all"));
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if file != path
        || name.len() < 2
        || !alnum(name.as_bytes()[0])
        || !name.bytes().all(|b| alnum(b) || b"+.-".contains(&b))
        || arch.is_empty()
        || !arch.bytes().all(|b| alnum(b) || b == b'-')
    {
        return Err(invalid.into());
    }
    Ok(pkg.into())
}

fn check_plan(plan: &str, pkg: &str) -> Result<(), String> {
    let mut removed = Vec::new();
    for line in plan.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("Remv" | "Purg") => removed.push(words.next().unwrap_or("")),
            Some("Inst" | "Conf") => return Err("APT 计划涉及其他变更，请使用系统包管理器".into()),
            _ => {}
        }
    }
    if removed != [pkg] && removed != [pkg.split(':').next().unwrap()] {
        return Err(format!(
            "无法安全地单独卸载 {pkg}，APT 计划移除: {}",
            removed.join(", ")
        ));
    }
    Ok(())
}

const QUERY: &str = "/usr/bin/dpkg-query";

use std::{collections::HashMap, sync::Mutex, time::Instant};

#[derive(Default)]
pub(super) struct Tickets(Mutex<HashMap<String, (Instant, String, String)>>);
impl Tickets {
    fn issue(&self, id: &str, snapshot: String) -> Result<String, String> {
        let mut bytes = [0; 24];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let token = hex::encode(bytes);
        let mut pending = self.0.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|_, (time, app, _)| time.elapsed().as_secs() < 300 && app != id);
        pending.insert(token.clone(), (Instant::now(), id.into(), snapshot));
        Ok(token)
    }
    fn consume(&self, id: &str, token: &str, snapshot: &str) -> Result<(), String> {
        if self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(token)
            .is_some_and(|(time, app, expected)| {
                time.elapsed().as_secs() < 300 && app == id && expected == snapshot
            })
        {
            Ok(())
        } else {
            Err("软件包或安装记录已改变，确认已失效".into())
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn archive_identity(path: &std::path::Path) -> Result<String, String> {
    let file = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or("无效的 deb 路径")?;
    ["Package", "Architecture", "Version"]
        .map(|field| query("/usr/bin/dpkg-deb", &["-f", file, field]).map(|s| s.trim().to_string()))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map(|v| v.join("|"))
}

fn matches_entry(app: &str, path: &str, name: &str, exec: &str) -> bool {
    let bin = path.rsplit('/').next().unwrap_or_default();
    let shared = [
        "wine", "wine64", "java", "env", "mono", "sh", "bash", "node", "electron", "perl", "ruby",
        "php", "snap", "flatpak", "xdg-open", "gio",
    ];
    !bin.is_empty()
        && !shared.contains(&bin)
        && !bin.starts_with("python")
        && name.eq_ignore_ascii_case(app)
        && (exec == path || (exec == bin && path == format!("/usr/bin/{bin}")))
}

#[cfg(target_os = "linux")]
fn verify_entry(package: &str, name: &str, path: &str) -> Result<(), String> {
    let list = query(QUERY, &["-L", package])?;
    for file in list
        .lines()
        .filter(|s| s.starts_with("/usr/share/applications/") && s.ends_with(".desktop"))
    {
        let Ok(data) = std::fs::read_to_string(file) else {
            continue;
        };
        let Some(entry) = yezi_scanner::linux::parse_desktop_entry_content("", &data) else {
            continue;
        };
        if matches_entry(
            name,
            path,
            &entry.name,
            entry.exec_bin.as_deref().unwrap_or(""),
        ) && owner(&query(QUERY, &["-S", "--", file])?, file)? == package
        {
            return Ok(());
        }
    }
    Err("无法通过桌面入口确认软件包归属，请使用系统包管理器".into())
}

#[cfg(target_os = "linux")]
pub(super) async fn review(
    state: &dyn super::InstallerHost,
    app: &yezi_model::models::InstalledApp,
    request: super::uninstall::Request,
) -> crate::AppResult<Option<super::leftovers::Outcome>> {
    use super::{leftovers::Outcome, uninstall::Request};
    use std::os::unix::fs::MetadataExt;
    let purge = matches!(&request, Request::Confirm { purge: true, .. });
    let (receipt, revision) = {
        let db = state.db()?;
        (super::managed::receipt(&db, app)?, db.inventory_revision())
    };
    let path = app.install_path.trim_matches('"').to_owned();
    let name = app.app_name.clone();
    let imported = app.install_method.eq_ignore_ascii_case("system_import");
    let (pkg, identity) = super::run_blocking(move || -> Result<_, String> {
        if !path.starts_with('/')
            || path.contains(['*', '?', '[', '\\', '\n', '\r'])
            || !std::path::Path::new(&path).is_file()
        {
            return Err("需要有效的 deb 主程序路径".into());
        }
        let pkg = preview_with(&path, purge, query)?;
        let installed = query(
            QUERY,
            &["-W", "-f=${Package}|${Architecture}|${Version}", &pkg],
        )?;
        if imported || receipt.is_none() {
            verify_entry(&pkg, &name, &path)?
        } else if receipt.as_deref() != Some(installed.as_str()) {
            return Err("安装凭据不匹配，请使用系统包管理器".into());
        }
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        Ok((
            pkg,
            (
                installed,
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec(),
            ),
        ))
    })
    .await??;
    let snapshot =
        serde_json::to_string(&(app, revision, &pkg, identity)).map_err(|e| e.to_string())?;
    let tickets = &state.install_locks().leftovers.deb;
    if state.db()?.inventory_revision() != revision {
        return Err("应用列表已改变，请重新确认".into());
    }
    match request {
        Request::Preview => Ok(Some(Outcome::ConfirmDeb {
            token: tickets.issue(&app.app_id, snapshot)?,
            package: pkg,
        })),
        Request::Confirm { token, .. } => {
            tickets.consume(&app.app_id, &token, &snapshot)?;
            let done = super::run_blocking(move || remove(&pkg, purge)).await??;
            Ok((!done).then_some(Outcome::Cancelled))
        }
    }
}

fn preview_with(
    path: &str,
    purge: bool,
    query: impl Fn(&str, &[&str]) -> Result<String, String>,
) -> Result<String, String> {
    let pkg = owner(&query(QUERY, &["-S", "--", path])?, path)?;
    let state = query(
        QUERY,
        &[
            "-W",
            "-f=${Status}|${Essential}|${Protected}|${Priority}",
            &pkg,
        ],
    )?;
    let fields: Vec<_> = state.split('|').collect();
    if !matches!(
        fields.as_slice(),
        [
            "install ok installed",
            "" | "no",
            "" | "no",
            "optional" | "extra" | "standard" | ""
        ]
    ) {
        return Err(format!("拒绝卸载受保护或状态异常的软件包 {pkg} ({state})"));
    }
    let op = if purge { "purge" } else { "remove" };
    check_plan(&query("/usr/bin/apt-get", &["-s", op, "--", &pkg])?, &pkg)?;
    Ok(pkg)
}

#[cfg(target_os = "linux")]
pub(super) fn remove(pkg: &str, purge: bool) -> Result<bool, String> {
    remove_with(
        pkg,
        purge,
        |args| {
            let out = Command::new("/usr/bin/pkexec")
                .args(args)
                .output()
                .map_err(|e| format!("pkexec: {e}"))?;
            if out.status.code() == Some(126) {
                return Ok(false);
            }
            if !out.status.success() {
                return Err(format!(
                    "dpkg: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            Ok(true)
        },
        query,
    )
}

fn remove_with(
    pkg: &str,
    purge: bool,
    authorize: impl FnOnce(&[&str]) -> Result<bool, String>,
    query: impl Fn(&str, &[&str]) -> Result<String, String>,
) -> Result<bool, String> {
    let op = if purge { "--purge" } else { "--remove" };
    if !authorize(&["/usr/bin/dpkg", op, "--", pkg])? {
        return Ok(false);
    }
    // A failed query must not masquerade as an absent package.
    let list = query(
        QUERY,
        &[
            "-W",
            "-f=${Package}\t${Architecture}\t${db:Status-Status}\n",
        ],
    )?;
    if list.is_empty() {
        return Err("dpkg 数据库为空，无法验证卸载".into());
    }
    for row in list.lines() {
        let mut cols = row.split('\t');
        let (Some(name), Some(arch), Some(status)) = (cols.next(), cols.next(), cols.next()) else {
            return Err("无法验证 dpkg 状态".into());
        };
        if (pkg == name || pkg == format!("{name}:{arch}"))
            && status != "not-installed"
            && (purge || status != "config-files")
        {
            return Err(format!("{pkg}: {status}"));
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmations_bind_the_install_and_expire() {
        let tickets = super::super::leftovers::Sessions::default().deb;
        let token = tickets.issue("x", "v1".into()).unwrap();
        assert!(tickets.consume("x", &token, "v2").is_err());
        assert!(tickets.consume("x", &token, "v1").is_err());
        let token = tickets.issue("x", "v2".into()).unwrap();
        tickets.0.lock().unwrap().get_mut(&token).unwrap().0 -= std::time::Duration::from_secs(301);
        assert!(tickets.consume("x", &token, "v2").is_err());
        assert!(!matches_entry("Foo", "/usr/bin/wine", "Foo", "wine"));
        assert!(!matches_entry("Foo", "/usr/bin/bar", "Bar", "bar"));
        assert!(matches_entry("Foo", "/usr/bin/foo", "Foo", "foo"));
    }
    #[test]
    fn exact_owner_only() {
        assert_eq!(
            owner("foo:amd64: /opt/foo\n", "/opt/foo").unwrap(),
            "foo:amd64"
        );
        for bad in [
            "-x: /opt/foo",
            "foo, bar: /opt/foo",
            "foo: /bin/foo",
            "foo: /opt/foo\nbar: /opt/foo",
            "foo*: /opt/foo",
        ] {
            assert!(owner(bad, "/opt/foo").is_err())
        }
    }
    #[test]
    fn preview_stops_on_protected_packages_or_unexpected_owner() {
        for (status, ok) in [
            ("install ok installed|||optional", true),
            ("install ok installed|yes||optional", false),
            ("install ok installed||yes|optional", false),
            ("install ok installed|||required", false),
        ] {
            let result = preview_with("/bin/foo", false, |tool, args| match args[0] {
                "-S" => Ok("foo:amd64: /bin/foo\n".into()),
                "-W" => Ok(status.into()),
                _ => {
                    assert!(ok);
                    assert_eq!(tool, "/usr/bin/apt-get");
                    assert_eq!(args, ["-s", "remove", "--", "foo:amd64"]);
                    Ok("Remv foo [1.0]".into())
                }
            });
            assert_eq!(result.is_ok(), ok)
        }
    }
    #[test]
    fn authorization_and_postconditions() {
        assert!(!remove_with("foo", false, |_| Ok(false), |_, _| panic!()).unwrap());
        assert!(remove_with("foo", false, |_| Err("denied".into()), |_, _| panic!()).is_err());
        for (purge, status, ok) in [
            (false, "config-files", true),
            (true, "config-files", false),
            (false, "installed", false),
            (true, "not-installed", true),
        ] {
            let result = remove_with(
                "foo:amd64",
                purge,
                |args| {
                    assert_eq!(
                        args,
                        [
                            "/usr/bin/dpkg",
                            if purge { "--purge" } else { "--remove" },
                            "--",
                            "foo:amd64"
                        ]
                    );
                    Ok(true)
                },
                |_, _| Ok(format!("foo\tamd64\t{status}\n")),
            );
            assert_eq!(result.is_ok(), ok)
        }
    }
    #[test]
    fn no_cascade() {
        assert!(check_plan("Remv foo [1.0]", "foo:amd64").is_ok());
        assert!(check_plan("Purg foo [1.0]", "foo").is_ok());
        for bad in [
            "",
            "Remv foo\nRemv desktop",
            "Inst foo",
            "Remv other",
            "Remv foo\nConf bar",
        ] {
            assert!(check_plan(bad, "foo").is_err())
        }
    }
}
