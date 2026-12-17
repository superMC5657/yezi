//! Debian installation and launch identity. Removal has its own, stricter policy.
use super::{
    host,
    policy::{self, DPKG, QUERY},
    Archive, Host, InstallerHost,
};
use crate::installer::{
    coordination, engine::ExternalInstallerRunner, managed, run_blocking, AssetKind,
};
use std::{path::Path, sync::Arc};
use yezi_model::models::InstalledApp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::installer) struct Identity {
    name: String,
    arch: String,
    version: String,
}

const FIELDS: &str = "-f=${Package}|${Architecture}|${Version}|${db:Status-Status}";

pub(super) fn partial(status: &str) -> bool {
    matches!(status, "unpacked" | "half-configured" | "half-installed")
}

impl Identity {
    pub(super) fn new(name: String, arch: String, version: String) -> Result<Self, String> {
        if !policy::valid(&format!("{name}:{arch}"), &version) {
            return Err("无效的 deb 软件包身份".into());
        }
        Ok(Self {
            name,
            arch,
            version,
        })
    }

    pub(in crate::installer) fn parse(raw: &str) -> Result<Self, String> {
        let mut fields = raw.split('|');
        let mut next = || fields.next().unwrap_or_default().to_owned();
        Self::new(next(), next(), next())
    }

    // Used only for ranking. The sealed control fields are authoritative.
    pub(in crate::installer) fn matches_asset(
        &self,
        asset: &yezi_model::models::ReleaseAsset,
    ) -> bool {
        use yezi_assets::DetectedArch;
        if asset.kind != "deb" {
            return false;
        }
        let name = asset.name.to_ascii_lowercase();
        let Some(tail) = name.strip_prefix(&self.name) else {
            return false;
        };
        let named = tail.starts_with(['_', '.'])
            || tail.strip_prefix('-').is_some_and(|v| {
                v.trim_start_matches('v')
                    .starts_with(|c: char| c.is_ascii_digit())
            });
        let compatible = match (
            DetectedArch::parse_alias(&self.arch),
            DetectedArch::parse_alias(&asset.arch),
        ) {
            (Some(a), Some(b)) => a == b || b == DetectedArch::Universal,
            _ => true,
        };
        named && compatible
    }

    pub(super) fn label(&self) -> String {
        format!("{}|{}|{}", self.name, self.arch, self.version)
    }
    pub(super) fn display_version(&self) -> String {
        yezi_scanner::linux::clean_distro_package_version(&self.version)
    }
    pub(super) fn state(&self, sys: &dyn Host) -> Result<Option<String>, String> {
        // dpkg-query exit 1 covers both a real miss and diagnostic errors. Only
        // a complete, valid listing containing the system's own dpkg is useful.
        let fmt = format!("{FIELDS}\n");
        let rows = sys.query(QUERY, &["-W", &fmt])?;
        let mut sentinel = false;
        let mut found = None;
        for line in rows.lines() {
            let mut f = line.split('|');
            let (Some(n), Some(a), Some(v), Some(s), None) =
                (f.next(), f.next(), f.next(), f.next(), f.next())
            else {
                return Err("系统包库记录不完整".into());
            };
            if n == "dpkg" && s == "installed" {
                sentinel = true;
            }
            if n == self.name && a == self.arch && !matches!(s, "config-files" | "not-installed") {
                if v.is_empty() || found.replace(line.to_owned()).is_some() {
                    return Err("系统包库记录不唯一".into());
                }
            }
        }
        if !sentinel {
            return Err("无法核实系统 dpkg 数据库".into());
        }
        Ok(found)
    }
    pub(super) fn id(&self) -> String {
        format!("{}:{}", self.name, self.arch)
    }

    fn query(sys: &dyn Host, package: &str, allow_repair: bool) -> Result<Self, String> {
        let row = sys
            .query(QUERY, &["-W", FIELDS, "--", package])
            .map_err(|_| format!("无法读取已安装的 deb 软件包 {package}"))?;
        let (identity, status) = row
            .trim_end()
            .rsplit_once('|')
            .ok_or("无法读取 deb 安装状态")?;
        if status != "installed" && !(allow_repair && partial(status)) {
            return Err(format!(
                "{package} 尚未配置完成（{status}），请检查软件包依赖"
            ));
        }
        let current = Self::parse(identity)?;
        if package != current.id() && package != current.name {
            return Err("deb 软件包名称或架构不匹配".into());
        }
        Ok(current)
    }

    fn owner(sys: &dyn Host, path: &str, allow_repair: bool) -> Result<Self, String> {
        let owner =
            policy::owner(sys, path).map_err(|_| format!("无法确认 {path} 所属的 deb 软件包"))?;
        Self::query(sys, &owner, allow_repair)
    }

    pub(super) fn attest(&self, sys: &dyn Host, path: &str) -> Result<String, String> {
        if Self::owner(sys, path, false)? != *self {
            return Err("deb 归档与已安装软件包不匹配，请核对安装结果".into());
        }
        // A missing file stamp must never grant removal rights after a later change.
        let stamp = sys.stamp(path).unwrap_or_else(|_| "unbound".into());
        Ok(format!(
            "{}|{}|{}|{stamp}",
            self.name, self.arch, self.version
        ))
    }

    /// A hidden, missing, or imported YeZi row says nothing about what dpkg
    /// installed. Inspect the real database before asking for authorization.
    fn check_system_version(&self, sys: &dyn Host) -> Result<(), String> {
        let format = format!("{FIELDS}\n");
        let rows = sys.query(QUERY, &["-W", &format])?;
        let mut sentinel = false;
        let mut exact = None;
        let mut other_arch = false;
        for line in rows.lines() {
            let mut f = line.split('|');
            let (Some(name), Some(arch), Some(version), Some(status), None) =
                (f.next(), f.next(), f.next(), f.next(), f.next())
            else {
                return Err("无法核实系统 deb 包清单，未执行安装".into());
            };
            if name == "dpkg" && status == "installed" {
                sentinel = true;
            }
            if name != self.name || matches!(status, "not-installed" | "config-files") {
                continue;
            }
            if !matches!(
                status,
                "installed" | "triggers-awaited" | "triggers-pending"
            ) && !partial(status)
            {
                return Err(format!("软件包 {name} 状态未知（{status}），未执行安装"));
            }
            let found = Self::new(name.into(), arch.into(), version.into())?;
            if found.arch == self.arch {
                if exact.replace(found).is_some() {
                    return Err("系统 deb 包身份不唯一".into());
                }
            } else {
                other_arch = true;
            }
        }
        if !sentinel {
            return Err("无法核实系统 dpkg 数据库，未执行安装".into());
        }
        if let Some(old) = exact {
            let result = sys.output(
                DPKG,
                &["--compare-versions", &self.version, "ge", &old.version],
            )?;
            match result.code {
                Some(0) if result.stderr.is_empty() => {}
                Some(1) if result.stderr.is_empty() => {
                    return Err(format!(
                        "候选版本 {} 低于已安装的 {}，未执行降级",
                        self.version, old.version
                    ))
                }
                _ => return Err("无法比较 deb 软件包版本，请检查 dpkg".into()),
            }
        } else if other_arch {
            return Err("已安装的同名软件包架构不匹配，未执行安装".into());
        }
        Ok(())
    }

    fn check_target(
        &self,
        sys: &dyn Host,
        previous: Option<(String, Option<String>)>,
        repair: Option<&str>,
    ) -> Result<(), String> {
        let native = sys.query(DPKG, &["--print-architecture"])?;
        if self.arch != "all"
            && self.arch != native.trim()
            && !sys
                .query(DPKG, &["--print-foreign-architectures"])?
                .lines()
                .any(|a| a == self.arch)
        {
            return Err(format!(
                "deb 架构 {} 与系统 {} 不兼容",
                self.arch,
                native.trim()
            ));
        }
        if let Some((path, receipt)) = previous {
            let current = match Self::owner(sys, &logical_path(sys, &path)?, true) {
                Ok(found) => found,
                Err(_)
                    if repair == Some(self.label().as_str())
                        && receipt
                            .as_deref()
                            .and_then(|r| Self::parse(r).ok())
                            .is_some_and(|old| old.id() == self.id()) =>
                {
                    // Only this exact archived operation can repair a moved entry point.
                    let live = Self::query(sys, &self.id(), true)?;
                    if live != *self {
                        return Err("待配置包的身份或版本已变化".into());
                    }
                    live
                }
                Err(error) => return Err(error),
            };
            if current.id() != self.id()
                || receipt
                    .as_deref()
                    .map(Self::parse)
                    .transpose()?
                    .is_some_and(|old| old.id() != current.id())
            {
                return Err(format!(
                    "原软件包 {} 与更新包 {} 不匹配，未执行安装",
                    current.id(),
                    self.id()
                ));
            }
        }
        self.check_system_version(sys)
    }

    pub(super) fn locate(&self, sys: &dyn Host, hints: &[String]) -> Result<String, String> {
        let list = sys.query(QUERY, &["-L", "--", &self.id()])?;
        let paths: std::collections::HashSet<_> = list
            .lines()
            .filter(|p| p.starts_with('/') && !p.contains("/../"))
            .collect();
        let mut desktop = Vec::new();
        for path in paths
            .iter()
            .filter(|p| p.starts_with("/usr/share/applications/") && p.ends_with(".desktop"))
        {
            if let Ok(text) = sys.desktop(path) {
                if let Some(bin) = yezi_scanner::linux::parse_desktop_entry_content(path, &text)
                    .and_then(|e| e.exec_bin)
                {
                    desktop.push(bin);
                }
            }
        }
        let mut candidates = Vec::new();
        for &path in &paths {
            let p = Path::new(path);
            let Some(file) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let bin = matches!(
                p.parent().and_then(|d| d.to_str()),
                Some(
                    "/usr/bin"
                        | "/usr/local/bin"
                        | "/usr/games"
                        | "/bin"
                        | "/sbin"
                        | "/usr/sbin"
                        | "/usr/local/sbin"
                )
            );
            let rank = if desktop.iter().any(|e| e == path) {
                0
            } else if bin && desktop.iter().any(|e| e == file) {
                1
            } else if file == self.name {
                2
            } else if hints.iter().any(|n| file.eq_ignore_ascii_case(n)) {
                3
            } else if bin {
                4
            } else if (p.starts_with("/opt")
                || p.starts_with("/usr/libexec")
                || p.starts_with("/usr/lib"))
                && !file.contains(".so")
                && !file.ends_with(".node")
            {
                5
            } else {
                continue;
            };
            let real = sys.root().join(&path[1..]);
            if real.is_file() && yezi_scanner::AppScanner::has_exec_permission(&real) {
                candidates.push((rank, !bin, path));
            }
        }
        // A sole executable can be a CLI with a name unrelated to the package.
        // Don't guess among multiple helpers in a private directory.
        if candidates.iter().filter(|(rank, _, _)| *rank == 5).count() > 1 {
            candidates.retain(|(rank, _, _)| *rank != 5);
        }
        candidates.sort_unstable();
        for (_, _, path) in candidates {
            let actual = sys.root().join(&path[1..]);
            let Ok(canonical) = actual.canonicalize() else {
                continue;
            };
            let Ok(logical) = logical_path(sys, &canonical.to_string_lossy()) else {
                continue;
            };
            // Merged /usr distributions may list a real file as /bin/foo even
            // though its parent directory resolves to /usr/bin.
            let entry = if paths.contains(logical.as_str()) {
                canonical
            } else if !actual.is_symlink() {
                actual
            } else {
                continue;
            };
            let real = entry.to_string_lossy();
            if let Ok(path) = logical_path(sys, &real) {
                if Self::owner(sys, &path, false).as_ref() == Ok(self) {
                    return Ok(real.into_owned());
                }
            }
        }
        Err(format!("{} 已安装，未能定位包内的程序入口", self.name))
    }
}

pub(super) fn logical_path(sys: &dyn Host, path: &str) -> Result<String, String> {
    let relative = Path::new(path)
        .strip_prefix(sys.root())
        .map_err(|_| "无效的 deb 安装路径")?;
    Ok(format!("/{}", relative.display()))
}

pub(in crate::installer) struct Deployment {
    pub path: String,
    pub version: String,
    pub receipt: String,
    pub intent: super::journal::Intent,
}

pub(in crate::installer) async fn deploy(
    state: &dyn InstallerHost,
    runner: ExternalInstallerRunner,
    source: &Path,
    digest: &str,
    target: super::Target<'_>,
    mut hints: Vec<String>,
    existing: Option<&InstalledApp>,
) -> crate::AppResult<Deployment> {
    // Limit aggregate shmem usage, including while the system authorization agent is open.
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _slot = SLOT.acquire().await.map_err(|_| "安装已停止")?;
    let sys = host(state)?;
    let previous = if let Some(app) = existing {
        let db = state.db()?;
        Some((app.install_path.clone(), managed::receipt(&db, app)?))
    } else {
        None
    };
    let source = source.to_owned();
    let repair = super::journal::Intent::repair_digest(state, &target, digest)?;
    let resuming = repair.is_some();
    let sealed_digest = digest.to_owned();
    let guard = coordination::current_guard().ok_or("缺少安装锁")?;
    let check = Arc::clone(&sys);
    let (archive, before) = run_blocking(move || -> crate::AppResult<(Archive, Option<String>)> {
        let file = Archive::prepare(&*check, &source, &sealed_digest)?;
        guard.lock_package(&file.identity.id())?;
        file.identity
            .check_target(&*check, previous, repair.as_deref())?;
        guard.invalidate()?;
        let before = file.identity.state(&*check)?;
        Ok((file, before))
    })
    .await??;
    let id = target.id;
    hints.push(id.rsplit('/').next().unwrap_or(id).to_owned());
    let configured = resuming
        && before.as_deref() == Some(format!("{}|installed", archive.identity.label()).as_str());
    let mut intent =
        super::journal::Intent::begin(state, &target, &archive.identity, digest, before, &hints)?;
    let outcome = if configured {
        Ok(())
    } else {
        runner(&archive.path, &AssetKind::Deb, id).await
    };
    let identity = archive.identity;
    drop(archive._file);
    if let Err(error) = outcome {
        let status = run_blocking(move || identity.state(&*sys)).await?;
        let partial = status
            .as_ref()
            .ok()
            .and_then(|s| s.as_deref())
            .is_some_and(|s| s.rsplit_once('|').is_some_and(|(_, v)| partial(v)));
        intent.failed(state, status)?;
        if partial {
            return Err(format!("软件包已部分安装，尚未完成配置。{error}").into());
        }
        return Err(error);
    }
    let (path, version, receipt) = run_blocking(move || -> crate::AppResult<_> {
        let live = Identity::query(&*sys, &identity.id(), false)?;
        if live != identity {
            return Err("系统安装的软件包版本与 deb 归档不符".into());
        }
        let path = live.locate(&*sys, &hints)?;
        let receipt = live.attest(&*sys, &logical_path(&*sys, &path)?)?;
        Ok((path, live.display_version(), receipt))
    })
    .await??;
    intent.observed(state, &path, &receipt)?;
    Ok(Deployment {
        path,
        version,
        receipt,
        intent,
    })
}
