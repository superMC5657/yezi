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

#[cfg(target_os = "linux")]
pub(super) fn preview(path: &str, purge: bool) -> Result<String, String> {
    if !path.starts_with('/')
        || path.contains(['*', '?', '[', '\\', '\n'])
        || !std::path::Path::new(path).is_file()
    {
        return Err("需要有效的 deb 主程序路径".into());
    }
    preview_with(path, purge, query)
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
