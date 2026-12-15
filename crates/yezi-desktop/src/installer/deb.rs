//! Package consent is bound by the shared review engine, not by a package-name ticket.
#![cfg(target_os = "linux")]
#[cfg(test)]
pub(super) mod consent;
mod policy;
mod system;
#[cfg(test)]
mod transaction;

use super::InstallerHost;
use policy::{identify, inspect, valid, Plan, System, MANUAL};
use std::sync::Arc;
use system::Native;
use yezi_model::models::InstalledApp;

pub(super) fn archive_identity(path: &std::path::Path) -> Result<String, String> {
    let file = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or("无效的 deb 路径")?;
    let field = |key| {
        Native
            .query("/usr/bin/dpkg-deb", &["-f", file, key])
            .map(|s| s.trim_end().to_string())
    };
    let (name, architecture, version) =
        (field("Package")?, field("Architecture")?, field("Version")?);
    if !valid(&format!("{name}:{architecture}"), &version) {
        return Err("无效的 deb 归档身份".into());
    }
    Ok(format!("{name}|{architecture}|{version}"))
}

fn installed(sys: &dyn System, app: &InstalledApp, raw: &str) -> Result<String, String> {
    let p = identify(sys, &app.install_path)?;
    if p.receipt != raw {
        return Err("deb 归档与已安装软件包不匹配，请核对安装结果".into());
    }
    Ok(format!("{}|{}", p.receipt, p.file))
}

pub(super) fn attest(app: &InstalledApp, raw: &str) -> Result<String, String> {
    installed(&Native, app, raw)
}

trait Host: System {
    fn authorize(&self, args: &[String]) -> Result<i32, String>;
}
impl Host for Native {
    fn authorize(&self, args: &[String]) -> Result<i32, String> {
        const PKEXEC: &str = "/usr/bin/pkexec";
        let guard = match yezi_net::config::active_process_app_config().channel {
            yezi_model::ReleaseChannel::Stable => "/usr/libexec/yezi-deb-guard",
            yezi_model::ReleaseChannel::Preview => "/usr/libexec/yezi-deb-guard-preview",
        };
        system::trusted(PKEXEC, true).map_err(|_| "缺少可信 pkexec，请使用系统包管理器")?;
        let helper =
            system::trusted(guard, true).map_err(|_| "未安装可信卸载助手，请使用系统包管理器")?;
        use std::os::unix::fs::MetadataExt;
        if helper.mode() & 0o6000 != 0 {
            return Err(MANUAL.into());
        }
        system::command(PKEXEC)
            .arg("--disable-internal-agent")
            .arg(guard)
            .args(args)
            .status()
            .map_err(|_| "无法启动系统授权")?
            .code()
            .ok_or("授权结果未知，请核对软件包状态".into())
    }
}

fn authorized(sys: &dyn Host, plan: &Plan, path: &str, purge: bool) -> Result<bool, String> {
    use policy::*;
    let args = [
        if purge { "purge" } else { "remove" }.into(),
        plan.package.id.clone(),
        plan.package.version.clone(),
        hash(path),
        plan.proof.clone(),
        (now() + EXPIRY).to_string(),
    ];
    match sys.authorize(&args)? {
        0 => {
            verify(sys, &plan.package.id, purge)?;
            Ok(true)
        }
        126 => Ok(false),
        127 => Err("系统未授予卸载权限".into()),
        STALE => Err("软件包已变化、无法复验或授权已过期，请重新确认".into()),
        BUSY => Err("无法锁定系统包管理器，请稍后重试".into()),
        FAILED => Err("dpkg 卸载未完成，请核对软件包状态".into()),
        PARTIAL => Err("软件包变更待核对，请使用系统包管理器".into()),
        _ => Err("授权结果未知，请核对软件包状态".into()),
    }
}

fn host(_state: &dyn InstallerHost) -> Result<Arc<dyn Host>, String> {
    #[cfg(test)]
    return _state
        .deb_fixture()
        .map(|sys| sys as Arc<dyn Host>)
        .ok_or_else(|| MANUAL.into());
    #[cfg(not(test))]
    Ok(Arc::new(Native))
}

async fn prepare(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
) -> crate::AppResult<Plan> {
    let path = app.install_path.trim_matches('"').to_owned();
    if super::plan::detect_external_pm(std::path::Path::new(&path), None).is_some() {
        return Err(MANUAL.into());
    }
    let receipt = {
        let db = state.db()?;
        super::managed::receipt(&db, app)
            .map_err(|_| "安装凭据已失配或不可读，请使用系统包管理器")?
    };
    let sys = host(state)?;
    let (plan, direct) = super::run_blocking(move || inspect(&*sys, &path, purge)).await??;
    let p = &plan.package;
    if let Some(proof) = &receipt {
        if proof != &p.receipt && proof != &format!("{}|{}", p.receipt, p.file) {
            return Err("安装凭据不匹配，请使用系统包管理器".into());
        }
    }
    if (receipt.is_none() || app.install_method.eq_ignore_ascii_case("system_import"))
        && direct
            .iter()
            .filter(|v| v.eq_ignore_ascii_case(&app.app_name))
            .count()
            != 1
    {
        return Err("无法通过桌面入口确认归属，请使用原包管理器或「取消纳管」".into());
    }
    Ok(plan)
}

pub(super) async fn preview(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
) -> crate::AppResult<(String, String)> {
    let plan = prepare(state, app, purge).await?;
    Ok((plan.label, plan.proof))
}
pub(super) async fn execute(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
    expected: &str,
) -> crate::AppResult<bool> {
    let plan = prepare(state, app, purge).await?;
    if expected != plan.proof {
        return Err("软件包或安装记录已改变，确认已失效".into());
    }
    let path = app.install_path.trim_matches('"').to_owned();
    let sys = host(state)?;
    Ok(super::run_blocking(move || authorized(&*sys, &plan, &path, purge)).await??)
}

/// Used for discovery hints only. The consent path always rechecks ownership.
pub(super) fn package_query(tool: &str, args: &[&str]) -> Option<String> {
    if cfg!(test) || !matches!(tool, policy::QUERY | "/usr/bin/rpm") {
        return None;
    }
    Native.query(tool, args).ok()
}

pub(super) fn install_status(argv: &[String]) -> Result<std::process::ExitStatus, String> {
    let [pkexec, dpkg, root, db, action, separator, path] = argv else {
        return Err(MANUAL.into());
    };
    if cfg!(test)
        || pkexec != "/usr/bin/pkexec"
        || dpkg != policy::DPKG
        || root != "--root=/"
        || db != "--admindir=/var/lib/dpkg"
        || action != "-i"
        || separator != "--"
        || !std::path::Path::new(path).is_absolute()
    {
        return Err(MANUAL.into());
    }
    system::trusted(pkexec, true)?;
    system::trusted(dpkg, true)?;
    system::command(pkexec)
        .args(&argv[1..])
        .status()
        .map_err(|e| e.to_string())
}
