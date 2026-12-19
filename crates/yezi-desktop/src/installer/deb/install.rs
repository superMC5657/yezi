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

/// Bounded advisory evidence: report only mandatory, unqualified dependencies
/// whose name (including virtual providers) is absent from a complete local
/// inventory. Versioned/alternative/architecture expressions remain dpkg's
/// responsibility. No resolver or system mutation is invoked here.
pub(super) fn missing_plain_dependencies(sys: &dyn Host, id: &Identity) -> Option<Vec<String>> {
    const INVENTORY: &str =
        "-f=${Package}\t${Architecture}\t${Version}\t${db:Status-Status}\t${Pre-Depends}\t${Depends}\t${Provides}\n";
    let inventory = sys.query(QUERY, &["-W", INVENTORY]).ok()?;
    let mut required = None;
    let mut anchor = false;
    let mut available = std::collections::BTreeSet::new();
    for row in inventory.lines() {
        let mut fields = row.split('\t');
        let (
            Some(name),
            Some(arch),
            Some(version),
            Some(status),
            Some(pre),
            Some(deps),
            Some(provides),
            None,
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            return None;
        };
        if name == id.name
            && arch == id.arch
            && version == id.version
            && partial(status)
            && required.replace([pre, deps]).is_some()
        {
            return None;
        }
        if name == "dpkg" && status == "installed" {
            anchor = true;
        }
        if !matches!(
            status,
            "installed" | "triggers-pending" | "triggers-awaited"
        ) {
            continue;
        }
        available.insert(name);
        for part in provides.split(',') {
            if let Some(name) = part.split_ascii_whitespace().next() {
                available.insert(name.split_once(':').map_or(name, |(base, _)| base));
            }
        }
    }
    let candidates = required?
        .into_iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .filter(|name| !available.contains(name) && policy::valid(&format!("{name}:all"), "0"))
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>();
    // If the set is too large, it is incomplete for the UI; do not imply an
    // exhaustive recommendation or construct a package-manager command.
    (anchor && candidates.len() <= 12 && candidates.iter().map(String::len).sum::<usize>() <= 256)
        .then(|| candidates.into_iter().collect())
}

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

    pub(in crate::installer) fn architecture(&self) -> Option<yezi_assets::DetectedArch> {
        if self.arch == "all" {
            Some(yezi_assets::DetectedArch::Universal)
        } else {
            yezi_assets::DetectedArch::parse_alias(&self.arch)
        }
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

    pub(super) fn name(&self) -> &str {
        &self.name
    }
    pub(super) fn label(&self) -> String {
        format!("{}|{}|{}", self.name, self.arch, self.version)
    }
    pub(super) fn display_version(&self) -> String {
        let raw = self
            .version
            .split_once(':')
            .map_or(self.version.as_str(), |(_, v)| v);
        // Debian splits the packaging revision at the *last* hyphen. Do not
        // truncate dates, genuine upstream prereleases, or an embedded hyphen.
        raw.rsplit_once('-')
            .map_or(raw, |(upstream, _)| upstream)
            .to_owned()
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
            if n == self.name
                && a == self.arch
                && !matches!(s, "config-files" | "not-installed")
                && (v.is_empty() || found.replace(line.to_owned()).is_some())
            {
                return Err("系统包库记录不唯一".into());
            }
        }
        if !sentinel {
            return Err("无法核实系统 dpkg 数据库".into());
        }
        Ok(found)
    }
    pub(super) fn current_installed(&self, sys: &dyn Host) -> Result<Option<Self>, String> {
        self.state(sys)?
            .and_then(|row| row.strip_suffix("|installed").map(Self::parse))
            .transpose()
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

    pub(super) fn owns(&self, sys: &dyn Host, real: &str) -> Result<bool, String> {
        let logical = logical_path(sys, real)?;
        Self::owner(sys, &logical, false).map(|owner| owner == *self)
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
        self.choose(sys, hints).map(|(path, _)| path)
    }
    fn choose(
        &self,
        sys: &dyn Host,
        hints: &[String],
    ) -> Result<(String, super::entry::Entry), String> {
        let mut winners = self.ranked_entries(sys, hints)?;
        match winners.len() {
            1 => Ok(winners.remove(0)),
            0 => Err(format!("{} 已安装，未能定位包内的程序入口", self.name)),
            _ => Err("软件包有多个不同的启动入口，请核对后选择".into()),
        }
    }
    pub(super) fn choose_explicit(
        &self,
        sys: &dyn Host,
        hints: &[String],
        selector: Option<&str>,
    ) -> Result<(String, super::entry::Entry), String> {
        let Some(selector) = selector else {
            return self.choose(sys, hints);
        };
        self.inspect_explicit(sys, hints, selector)?
            .ok_or_else(|| "所选 deb 启动入口已变化或不唯一，请重新扫描".into())
    }

    /// An empty result is evidence from a complete package lookup; a failed
    /// dpkg or filesystem lookup must not withdraw an existing selection.
    pub(super) fn inspect_explicit(
        &self,
        sys: &dyn Host,
        hints: &[String],
        selector: &str,
    ) -> Result<Option<(String, super::entry::Entry)>, String> {
        let mut matching =
            self.ranked_entries_checked(sys, hints)?
                .into_iter()
                .filter(|(path, entry)| {
                    logical_path(sys, path)
                        .is_ok_and(|logical| entry.selector(&logical) == selector)
                });
        let first = matching.next();
        Ok(if matching.next().is_some() {
            None
        } else {
            first
        })
    }

    pub(super) fn ranked_entries(
        &self,
        sys: &dyn Host,
        hints: &[String],
    ) -> Result<Vec<(String, super::entry::Entry)>, String> {
        self.rank_entries(sys, hints, false)
    }

    pub(super) fn ranked_entries_checked(
        &self,
        sys: &dyn Host,
        hints: &[String],
    ) -> Result<Vec<(String, super::entry::Entry)>, String> {
        self.rank_entries(sys, hints, true)
    }

    fn rank_entries(
        &self,
        sys: &dyn Host,
        hints: &[String],
        checked: bool,
    ) -> Result<Vec<(String, super::entry::Entry)>, String> {
        let list = sys.query(QUERY, &["-L", "--", &self.id()])?;
        let paths: std::collections::HashSet<_> = list
            .lines()
            .filter(|p| p.starts_with('/') && !p.contains("/../"))
            .collect();
        let mut desktop = Vec::new();
        let mut declares_desktop = false;
        for path in paths
            .iter()
            .filter(|p| p.starts_with("/usr/share/applications/") && p.ends_with(".desktop"))
        {
            declares_desktop = true;
            match sys.desktop(path) {
                Ok(text) => {
                    if let Some(entry) = super::entry::parse(path, &text) {
                        desktop.push(entry);
                    }
                }
                Err(error) if checked && !file_confirmed_missing(&sys.root().join(&path[1..])) => {
                    return Err(error);
                }
                Err(_) => {}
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
            let belongs = |name: &str| name == path || (bin && name == file);
            let named = desktop
                .iter()
                .filter(|e| belongs(&e.exe))
                .collect::<Vec<_>>();
            let prev = hints.iter().any(|v| v == path);
            let matching_name = |n: &str| {
                hints.iter().any(|h| h.eq_ignore_ascii_case(n))
                    || n.eq_ignore_ascii_case(&self.name)
            };
            let mut ranks = Vec::new();
            for e in named {
                if e.try_exec.as_ref().is_some_and(|s| !belongs(s)) {
                    continue;
                }
                let primary = matching_name(&e.name) || matching_name(file);
                let subsidiary = desktop.iter().any(|other| {
                    e.name
                        .strip_prefix(&other.name)
                        .is_some_and(|suffix| suffix.starts_with([' ', '-', '(']))
                });
                if subsidiary && !primary && !prev {
                    continue;
                }
                let rank = if prev {
                    0
                } else if primary {
                    1
                } else if !subsidiary {
                    2
                } else {
                    6
                };
                ranks.push((rank, e.clone()));
            }
            let rank = if prev {
                0
            } else if file == self.name || matching_name(file) {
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
            let is_file = match real.metadata() {
                Ok(meta) => meta.is_file(),
                Err(error) if checked && error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.to_string());
                }
                Err(_) => false,
            };
            if is_file && yezi_scanner::AppScanner::has_exec_permission(&real) {
                if ranks.is_empty() {
                    if declares_desktop {
                        continue;
                    }
                    ranks.push((rank, super::entry::Entry::default()));
                }
                for (r, e) in ranks {
                    candidates.push((r, path, e));
                }
            }
        }
        candidates.sort_unstable();
        let mut winners = Vec::new();
        let mut best = None;
        for (r, path, entry_spec) in candidates {
            if best.is_some_and(|v| r > v) {
                break;
            }
            let actual = sys.root().join(&path[1..]);
            let canonical = match actual.canonicalize() {
                Ok(path) => path,
                Err(error) if checked && error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.to_string());
                }
                Err(_) => continue,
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
                let owned = match Self::owner(sys, &path, false) {
                    Ok(owner) => &owner == self,
                    Err(error) if checked => return Err(error),
                    Err(_) => false,
                };
                if owned {
                    best = Some(r);
                    let repeated = winners
                        .iter()
                        .any(|(p, e): &(String, super::entry::Entry)| {
                            p == &real && e.args == entry_spec.args && e.env == entry_spec.env
                        });
                    if !repeated {
                        winners.push((real.into_owned(), entry_spec));
                    }
                }
            }
        }
        Ok(winners)
    }
}

fn file_confirmed_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// Preserve the package selected by the user, not a package guessed from its
/// repository slug. Directory/unknown/non-Debian imports keep their old format.
pub fn import_evidence(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    selected_package: Option<&str>,
) -> crate::AppResult<Option<String>> {
    if app.install_method != "system_import" || !Path::new(&app.install_path).is_file() {
        return Ok(None);
    }
    let Ok(sys) = host(state) else {
        return Ok(None);
    };
    let catalog = state.get_catalog_item(&app.app_id);
    import_evidence_in(&*sys, catalog.as_ref(), app, selected_package)
}

fn import_evidence_in(
    sys: &dyn Host,
    catalog: Option<&yezi_model::CatalogItem>,
    app: &InstalledApp,
    selected_package: Option<&str>,
) -> crate::AppResult<Option<String>> {
    if !Path::new(&app.install_path).is_file() {
        return Ok(None);
    }
    let Ok(path) = logical_path(sys, &app.install_path) else {
        return Ok(None);
    };
    let Ok(owner) = policy::owner(sys, &path) else {
        return Ok(None);
    };
    let id = Identity::query(sys, &owner, false)?;
    if selected_package.is_some_and(|p| !p.is_empty() && p != id.name && p != id.id()) {
        return Err("所选程序和已登记的软件包不匹配".into());
    }
    let pkg_path = Path::new(&path);
    let binary = pkg_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let app_name = catalog
        .as_ref()
        .map(|c| c.name.as_str())
        .unwrap_or(&app.app_name);
    if let Some(c) = catalog {
        let ids = c.get_native_identifiers();
        let specific: Vec<_> = ids
            .iter()
            .filter(|v| !v.eq_ignore_ascii_case(&c.repo))
            .collect();
        if !specific.is_empty()
            && binary.eq_ignore_ascii_case(&c.repo)
            && id.name.eq_ignore_ascii_case(&c.repo)
            && !specific
                .iter()
                .any(|v| v.eq_ignore_ascii_case(binary) || v.eq_ignore_ascii_case(&id.name))
        {
            return Err("仅匹配通用仓库名，请选择应用的专用程序入口".into());
        }
    }
    let mut visible = Vec::new();
    for desktop in sys
        .query(QUERY, &["-L", "--", &id.id()])?
        .lines()
        .filter(|p| p.starts_with("/usr/share/applications/") && p.ends_with(".desktop"))
    {
        if let Ok(text) = sys.desktop(desktop) {
            if let Some(e) = super::entry::parse(desktop, &text) {
                visible.push(e);
            }
        }
    }
    if !visible.is_empty()
        && !visible.iter().any(|e| {
            e.name.eq_ignore_ascii_case(app_name)
                && (e.exe == path
                    || e.exe == binary
                    || catalog.is_some_and(|c| {
                        c.get_native_identifiers().iter().any(|h| {
                            h.eq_ignore_ascii_case(binary) && !h.eq_ignore_ascii_case(&c.repo)
                        })
                    }))
        })
    {
        return Err("所选程序所属桌面应用与导入对象不一致".into());
    }
    if visible.is_empty()
        && !selected_package.is_some_and(|p| p == id.name || p == id.id())
        && !catalog.is_some_and(|c| {
            c.get_native_identifiers()
                .iter()
                .any(|h| h.eq_ignore_ascii_case(binary) || h.eq_ignore_ascii_case(&id.name))
        })
    {
        return Ok(None);
    }
    Ok(Some(id.attest(sys, &path)?))
}
/// Older imports can lack a receipt entirely. When a catalog explicitly names
/// a Linux executable, never repair or act on a system path via its generic
/// repo name without independently rechecking the *selected* package and entry.
pub(in crate::installer) fn guard_legacy_import(
    state: &dyn InstallerHost,
    app: &InstalledApp,
) -> crate::AppResult<()> {
    check_legacy_import(
        state.get_catalog_item(&app.app_id),
        state.package_probe(),
        host(state),
        app,
    )
}

pub(in crate::installer) async fn guard_legacy_import_async(
    state: &dyn InstallerHost,
    app: &InstalledApp,
) -> crate::AppResult<()> {
    let catalog = state.get_catalog_item(&app.app_id);
    let probe = state.package_probe();
    let sys = host(state);
    let app = app.clone();
    run_blocking(move || check_legacy_import(catalog, probe, sys, &app)).await?
}

fn check_legacy_import(
    catalog: Option<yezi_model::CatalogItem>,
    package_probe: crate::installer::blocking_io::PackageProbe,
    sys: Result<Arc<dyn Host>, String>,
    app: &InstalledApp,
) -> crate::AppResult<()> {
    if app.install_method != "system_import" {
        return Ok(());
    }
    let Some(c) = catalog else {
        return Ok(());
    };
    if !c
        .get_native_identifiers()
        .iter()
        .any(|n| !n.eq_ignore_ascii_case(&c.repo))
    {
        return Ok(());
    }
    if app.install_path.trim().is_empty() {
        return Err("原系统入口缺失，请重新扫描并选择实际程序".into());
    }
    let sys = sys?;
    let Ok(logical) = logical_path(&*sys, &app.install_path) else {
        return Ok(());
    };
    if ![
        "/usr/bin/",
        "/usr/sbin/",
        "/bin/",
        "/sbin/",
        "/usr/lib/",
        "/usr/libexec/",
        "/opt/",
    ]
    .iter()
    .any(|root| logical.starts_with(root))
        || logical.to_ascii_lowercase().ends_with(".appimage")
    {
        return Ok(());
    }
    // Fedora and other non-dpkg systems have no Debian receipt to recover.
    // Keep the previously selected executable, but require its *actual* name
    // to match a specific catalog identifier: a generic slug or symlink to
    // another program is not evidence of this product.
    let real = Path::new(&app.install_path);
    let specific = |p: &Path| {
        p.file_name().and_then(|v| v.to_str()).is_some_and(|n| {
            c.get_native_identifiers()
                .iter()
                .any(|v| v.eq_ignore_ascii_case(n) && !v.eq_ignore_ascii_case(&c.repo))
        })
    };
    let absent = |path: &str| matches!(std::fs::symlink_metadata(sys.root().join(path)), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    let not_debian = (absent("var/lib/dpkg") && absent("usr/bin/dpkg-query"))
        || (sys.root() == Path::new("/")
            && super::package_ownership(&app.install_path, super::Manager::Deb)
                == super::Ownership::Unowned);
    if not_debian
        || matches!(
            package_probe(&app.install_path),
            Some(Some(crate::installer::AssetKind::Rpm))
        )
    {
        if real.is_absolute()
            && real.is_file()
            && specific(real)
            && real.canonicalize().ok().as_deref().is_some_and(specific)
            && yezi_scanner::AppScanner::has_exec_permission(real)
        {
            return Ok(());
        }
        return Err("原系统入口无法核实，请重新扫描并选择实际程序".into());
    }
    if import_evidence_in(&*sys, Some(&c), app, None)?.is_none() {
        return Err("原系统入口无法核实，请重新扫描并选择实际程序".into());
    }
    Ok(())
}

pub(super) fn selected_entry_key(receipt: &str) -> Option<&str> {
    let key = receipt.split('|').nth(3)?.strip_prefix("choice:")?;
    (receipt.ends_with("|unbound")
        && key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then_some(key)
}

pub(super) fn selected_entry_receipt(identity: &Identity, key: &str) -> String {
    format!("{}|choice:{key}|unbound", identity.label())
}

pub(in crate::installer) fn launch(
    state: &dyn InstallerHost,
    app: &InstalledApp,
) -> crate::AppResult<bool> {
    let sys = host(state)?;
    let rec = {
        let db = state.db()?;
        managed::receipt(&db, app)?.ok_or("原 deb 的软件包身份待核对")?
    };
    let id = Identity::parse(&rec)?;
    let old = logical_path(&*sys, &app.install_path)?;
    if Identity::owner(&*sys, &old, false).as_ref() != Ok(&id) {
        return Err("原 deb 的程序入口已失效，请刷新已安装列表".into());
    }
    let (p, mut entry) = id.choose_explicit(
        &*sys,
        &[old.clone(), app.app_name.clone()],
        selected_entry_key(&rec),
    )?;
    let path = if p == app.install_path {
        Path::new(&p)
    } else {
        // Explicit, re-attested distro CLI wrapper, alongside a separately
        // verified GUI entry in the same package. Preserve the user's choice,
        // not hidden desktop arguments or a different package's binary.
        let leaf = Path::new(&old)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let named = state.get_catalog_item(&app.app_id).is_some_and(|c| {
            c.get_native_identifiers()
                .iter()
                .any(|v| v.eq_ignore_ascii_case(leaf) && !v.eq_ignore_ascii_case(&c.repo))
        });
        if app.install_method != "system_import"
            || !named
            || !old.starts_with("/usr/bin/")
            || !Path::new(&app.install_path).is_file()
            || !yezi_scanner::AppScanner::has_exec_permission(Path::new(&app.install_path))
            || import_evidence(state, app, Some(&id.id()))?.as_deref() != Some(&rec)
        {
            return Err("原 deb 的程序入口已变化，请刷新已安装列表".into());
        }
        entry = super::entry::Entry::default();
        Path::new(&app.install_path)
    };
    std::process::Command::new(path)
        .args(entry.args)
        .envs(entry.env)
        .current_dir(path.parent().ok_or("无效的程序入口")?)
        .spawn()
        .map_err(|e| format!("启动 deb 程序失败：{e}"))?;
    Ok(true)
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
        let receipt = {
            let db = state.db()?;
            managed::receipt(&db, app)?
        };
        if receipt.is_none() {
            guard_legacy_import_async(state, app).await?;
        }
        Some((app.install_path.clone(), receipt))
    } else {
        None
    };
    if let Some(app) = existing {
        if let Ok(old) = logical_path(&*sys, &app.install_path) {
            hints.push(old);
        }
    }
    let chosen = previous
        .as_ref()
        .and_then(|(_, proof)| proof.as_deref())
        .and_then(selected_entry_key)
        .map(str::to_owned);
    let source = source.to_owned();
    let repair = super::journal::Intent::repair_digest(state, &target, digest)?;
    let resuming = repair.as_ref().is_some_and(|(_, partial)| *partial);
    let repair = repair.map(|(label, _)| label);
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
        let (status, partial, missing) = run_blocking(move || {
            let status = identity.state(&*sys);
            let partial = status
                .as_ref()
                .ok()
                .and_then(|s| s.as_deref())
                .is_some_and(|s| {
                    s.rsplit_once('|')
                        .is_some_and(|(label, v)| label == identity.label() && partial(v))
                });
            let missing = if partial {
                missing_plain_dependencies(&*sys, &identity).unwrap_or_default()
            } else {
                Vec::new()
            };
            (status, partial, missing)
        })
        .await?;
        intent.failed(state, status, &missing)?;
        if partial {
            return Err(format!("{}。{error}", super::journal::repair_feedback(&missing)).into());
        }
        return Err(error);
    }
    let observation = run_blocking(move || -> crate::AppResult<_> {
        let live = Identity::query(&*sys, &identity.id(), false)?;
        if live != identity {
            return Err("系统安装的软件包版本与 deb 归档不符".into());
        }
        let (path, _) = live
            .choose_explicit(&*sys, &hints, chosen.as_deref())
            .map_err(|e| format!("系统包已配置，程序入口待核对：{e}"))?;
        let receipt = if let Some(key) = &chosen {
            selected_entry_receipt(&live, key)
        } else if configured {
            // An outside package manager completed configuration. Identity can
            // recover accounting, but does not establish exclusive removal rights.
            format!("{}|unbound", live.label())
        } else {
            live.attest(&*sys, &logical_path(&*sys, &path)?)?
        };
        Ok((path, live.display_version(), receipt))
    })
    .await?;
    let (path, version, receipt) = match observation {
        Ok(value) => value,
        Err(e) => {
            intent.needs_review(state, &e.to_string())?;
            return Err(e);
        }
    };
    intent.observed(state, &path, &receipt, !configured)?;
    Ok(Deployment {
        path,
        version,
        receipt,
        intent,
    })
}

#[test]
fn debian_display_keeps_upstream_dates_and_prereleases() {
    for (raw, display) in [
        ("1:1.5.0-2", "1.5.0"),
        ("2.0~rc1-1", "2.0~rc1"),
        ("2026-10-29-3", "2026-10-29"),
        ("2.0+git5", "2.0+git5"),
    ] {
        let id = Identity::new("editor".into(), "all".into(), raw.into()).unwrap();
        assert_eq!(id.display_version(), display);
    }
}
