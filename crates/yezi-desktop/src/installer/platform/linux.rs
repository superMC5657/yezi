#![cfg(any(target_os = "linux", test))]

#[cfg(target_os = "linux")]
use super::InstallOutcome;
use std::path::Path;

/// Linux 提权安装 argv 纯函数（供单测直调锁定真实实现）。
pub fn deb_install_argv(path: &Path) -> Vec<String> {
    vec![
        "/usr/bin/pkexec".to_string(),
        "/usr/bin/dpkg".to_string(),
        "--root=/".to_string(),
        "--admindir=/var/lib/dpkg".to_string(),
        "--refuse-downgrade".to_string(),
        "-i".to_string(),
        "--".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// `flag` is `-i` for a new package or `-U` for the bound one. Without
/// `--oldpackage`, rpm refuses to replace a newer installed version.
pub(in crate::installer) fn rpm_install_argv(path: &Path, db: &Path, flag: &str) -> Vec<String> {
    vec![
        "/usr/bin/pkexec".to_string(),
        "/usr/bin/rpm".to_string(),
        "--root".into(),
        "/".into(),
        "--dbpath".into(),
        db.to_string_lossy().into_owned(),
        flag.into(),
        "--".into(),
        path.to_string_lossy().to_string(),
    ]
}

/// No `--nodeps`: rpm refuses an erase that would break another package.
pub(in crate::installer) fn rpm_erase_argv(nevra: &str, db: &Path) -> Vec<String> {
    vec![
        "/usr/bin/pkexec".to_string(),
        "/usr/bin/rpm".to_string(),
        "--root".into(),
        "/".into(),
        "--dbpath".into(),
        db.to_string_lossy().into_owned(),
        "-e".into(),
        "--".into(),
        nevra.into(),
    ]
}

/// `dpkg -L <pkg>` 查询 argv 纯函数。
pub fn dpkg_list_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/dpkg-query".to_string(),
        "-L".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `rpm -ql <pkg>` 查询 argv 纯函数。
pub fn rpm_list_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/rpm".to_string(),
        "-ql".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `dpkg-query -W -f=${Version} <pkg>` 版本查询 argv 纯函数。
pub fn dpkg_query_version_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/dpkg-query".to_string(),
        "-W".to_string(),
        "-f=${Version}".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `rpm -q --qf %{VERSION} <pkg>` 版本查询 argv 纯函数。
pub fn rpm_query_version_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/rpm".to_string(),
        "-q".to_string(),
        "--qf".to_string(),
        "%{VERSION}".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

fn resolve_via_pkg_manager(
    package_names: &[String],
    candidates: &[String],
    list_argv: fn(&str) -> Vec<String>,
) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        for pkg in package_names {
            let p = pkg.trim();
            if p.is_empty() {
                continue;
            }
            let argv = list_argv(p);
            let (prog, args) = argv.split_first()?;
            let Some(text) = super::super::deb::package_query(
                prog,
                &args.iter().map(String::as_str).collect::<Vec<_>>(),
            ) else {
                continue;
            };
            if let Some(found) =
                yezi_scanner::AppScanner::pick_and_canonicalize_package_path(&text, candidates)
            {
                return Some(found);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (package_names, candidates, list_argv);
        None
    }
}

pub fn resolve_deb_installed_path(
    package_names: &[String],
    candidates: &[String],
) -> Option<String> {
    resolve_via_pkg_manager(package_names, candidates, dpkg_list_argv)
}

pub fn resolve_rpm_installed_path(
    package_names: &[String],
    candidates: &[String],
) -> Option<String> {
    resolve_via_pkg_manager(package_names, candidates, rpm_list_argv)
}

fn query_pkg_version(
    package_names: &[String],
    ver_argv: fn(&str) -> Vec<String>,
) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        for pkg in package_names {
            let p = pkg.trim();
            if p.is_empty() {
                continue;
            }
            let argv = ver_argv(p);
            let (prog, args) = argv.split_first()?;
            let Some(output) = super::super::deb::package_query(
                prog,
                &args.iter().map(String::as_str).collect::<Vec<_>>(),
            ) else {
                continue;
            };
            let ver = output.trim().to_string();
            if !ver.is_empty() {
                return Some(ver);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (package_names, ver_argv);
        None
    }
}

pub fn resolve_deb_installed_version(package_names: &[String]) -> Option<String> {
    query_pkg_version(package_names, dpkg_query_version_argv)
}

pub fn resolve_rpm_installed_version(package_names: &[String]) -> Option<String> {
    query_pkg_version(package_names, rpm_query_version_argv)
}

#[cfg(target_os = "linux")]
type PackageOwner = Option<Option<(crate::installer::AssetKind, Option<String>)>>;

#[cfg(target_os = "linux")]
pub(super) fn package_owner(
    path: &str,
    probe: impl Fn(&str, super::super::deb::Manager) -> super::super::deb::Ownership,
    deb_version: impl Fn(&str) -> Option<String>,
) -> PackageOwner {
    use super::super::deb::{Manager, Ownership::*};
    use crate::installer::AssetKind;
    let clean = path.trim().trim_matches('"');
    let deb = probe(clean, Manager::Deb);
    let rpm = probe(clean, Manager::Rpm);
    let (kind, version) = match (deb, rpm) {
        (Unowned, Unowned) => return None,
        (Owned(name), Unowned) => (AssetKind::Deb, deb_version(&name)),
        (Unowned, Owned(version)) => (AssetKind::Rpm, Some(version)),
        _ => return Some(None),
    };
    Some(Some((
        kind,
        version.map(|v| yezi_scanner::linux::clean_distro_package_version(&v)),
    )))
}

/// Only a completed, negative search permits the external single-file route.
#[cfg(target_os = "linux")]
pub fn probe_package_owner_by_path(path: &str) -> Option<Option<crate::installer::AssetKind>> {
    package_owner(path, super::super::deb::package_ownership, |_| None)
        .map(|owner| owner.map(|(kind, _)| kind))
}

/// Package version for display, not removal authority.
pub fn resolve_package_owner_by_path(
    path: &str,
) -> Option<(crate::installer::AssetKind, Option<String>)> {
    #[cfg(target_os = "linux")]
    {
        package_owner(path, super::super::deb::package_ownership, |name| {
            resolve_deb_installed_version(&[name.to_owned()])
        })
        .flatten()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}

/// AppImage 赋权 argv 纯函数。
pub fn appimage_chmod_argv(path: &Path) -> Vec<String> {
    vec![
        "chmod".to_string(),
        "+x".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// AppImage 启动 argv 纯函数（单元素：路径本身）。
pub fn appimage_launch_argv(path: &Path) -> Vec<String> {
    vec![path.to_string_lossy().to_string()]
}

#[cfg(target_os = "linux")]
pub(in crate::installer) fn check_appimage_header(
    input: &mut (impl std::io::Read + std::io::Seek),
) -> Result<(), String> {
    appimage_header_for(input, yezi_assets::TargetHost::current().arch)
}

#[cfg(target_os = "linux")]
fn appimage_header_for(
    input: &mut (impl std::io::Read + std::io::Seek),
    arch: yezi_assets::DetectedArch,
) -> Result<(), String> {
    use std::io::SeekFrom;
    use yezi_assets::DetectedArch::*;
    let msg = "文件缺少有效的 AppImage 可执行文件头";
    let err = |_: std::io::Error| msg.to_owned();
    let len = input.seek(SeekFrom::End(0)).map_err(err)?;
    input.rewind().map_err(err)?;
    let mut header = [0u8; 64];
    input.read_exact(&mut header[..52]).map_err(err)?;
    let class = header[4];
    let le = header[5] == 1;
    if &header[..4] != b"\x7fELF"
        || !matches!(class, 1 | 2)
        || !matches!(header[5], 1 | 2)
        || header[6] != 1
        || &header[8..10] != b"AI"
        || !matches!(header[10], 1 | 2)
    {
        return Err(msg.into());
    }
    if class == 2 {
        input.read_exact(&mut header[52..]).map_err(err)?;
    }
    let u16_at = |b: &[u8], i: usize| {
        if le {
            u16::from_le_bytes([b[i], b[i + 1]])
        } else {
            u16::from_be_bytes([b[i], b[i + 1]])
        }
    };
    let uint = |b: &[u8]| {
        b.iter().enumerate().fold(0u64, |n, (i, &x)| {
            n | ((x as u64) << (8 * if le { i } else { b.len() - i - 1 }))
        })
    };
    let fmt = match arch {
        X86_64 => (2, 62, true),
        X86 => (1, 3, true),
        Aarch64 => (2, 183, cfg!(target_endian = "little")),
        Armv6 | Armv7 => (1, 40, cfg!(target_endian = "little")),
        Riscv64 => (2, 243, true),
        Ppc64le => (2, 21, true),
        S390x => (2, 22, false),
        Loongarch64 => (2, 258, true),
        Mips64 => (2, 8, cfg!(target_endian = "little")),
        Universal => return Err("无法核实本机 AppImage 架构".into()),
    };
    if (class, u16_at(&header, 18), le) != fmt {
        return Err(format!("AppImage 文件实际架构与 {} 不匹配", arch.as_str()));
    }
    let (sizepos, phoff, phsize) = if class == 2 {
        (52, uint(&header[32..40]), 56)
    } else {
        (40, uint(&header[28..32]), 32)
    };
    let entries = u16_at(&header, sizepos + 4);
    let eh = if class == 2 { 64 } else { 52 };
    if !matches!(u16_at(&header, 16), 2 | 3)
        || uint(&header[20..24]) != 1
        || u16_at(&header, sizepos) != eh
        || u16_at(&header, sizepos + 2) != phsize
        || !(1..=1024).contains(&entries)
        || phoff < u64::from(eh)
        || phoff
            .checked_add(u64::from(phsize) * u64::from(entries))
            .is_none_or(|end| end > len)
    {
        return Err(msg.into());
    }
    input.seek(SeekFrom::Start(phoff)).map_err(err)?;
    let mut entry = [0u8; 56];
    for _ in 0..entries {
        input
            .read_exact(&mut entry[..usize::from(phsize)])
            .map_err(err)?;
        if uint(&entry[..4]) != 1 {
            continue;
        }
        let (off, size, mem, flags) = if class == 2 {
            (
                uint(&entry[8..16]),
                uint(&entry[32..40]),
                uint(&entry[40..48]),
                uint(&entry[4..8]),
            )
        } else {
            (
                uint(&entry[4..8]),
                uint(&entry[16..20]),
                uint(&entry[20..24]),
                uint(&entry[24..28]),
            )
        };
        if flags & 1 != 0
            && size > 0
            && mem >= size
            && off.checked_add(size).is_some_and(|end| end <= len)
        {
            return Ok(());
        }
    }
    Err(msg.into())
}

// A real, host-native ELF image with the AppImage marker and an inert payload.
// Tests read or place these bytes; they never execute the fixture.
#[cfg(all(test, target_os = "linux"))]
pub(in crate::installer) fn image_fixture(payload: u8) -> Vec<u8> {
    let mut bytes = std::fs::read("/bin/true").expect("Linux coreutils fixture");
    bytes[8..11].copy_from_slice(b"AI\x02");
    bytes.push(payload);
    bytes
}

/// Place a downloaded AppImage without touching any unbound target. Keep the
/// previous object until the caller has durably recorded the result.
#[cfg(target_os = "linux")]
pub(in crate::installer) fn place_appimage(
    src: &Path,
    dst: &Path,
    expected: Option<&str>,
    sha256: &str,
    journal: &crate::installer::review::Previous,
) -> Result<(String, Option<std::path::PathBuf>), String> {
    place_appimage_with(
        src,
        dst,
        expected,
        sha256,
        journal,
        crate::installer::protected::relocate,
    )
}

#[cfg(target_os = "linux")]
fn place_appimage_with(
    src: &Path,
    dst: &Path,
    expected: Option<&str>,
    sha256: &str,
    journal: &crate::installer::review::Previous,
    mut relocate: impl FnMut(&Path, &Path, &str) -> crate::AppResult<()>,
) -> Result<(String, Option<std::path::PathBuf>), String> {
    use crate::installer::single_file;
    use rustix::fs::{mkdirat, openat, Mode, OFlags, CWD};
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File},
        io::{self, Read, Seek, Write},
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
        path::Component,
    };

    let failure = |e: io::Error| e.to_string();
    if sha256.len() != 64
        || !sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || !dst.is_absolute()
        || dst
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("appimage"))
        || !dst
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(single_file::safe_component)
    {
        return Err("AppImage 目标或校验值无效".into());
    }
    let parent = dst.parent().ok_or("缺少 AppImage 目标目录")?;
    let check_target = || match expected {
        Some(proof) if single_file::proof(dst).as_deref() == Ok(proof) => Ok(()),
        Some(_) => Err("原 AppImage 文件不匹配或已变化".to_owned()),
        None if dst
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound) =>
        {
            Ok(())
        }
        None => Err("AppImage 目标已存在或无法核实，未替换".into()),
    };
    check_target()?;
    // 045 promises executable mode 0755 for new managed images. Updates
    // preserve discretionary read/execute access but never propagate write or privilege bits.
    let executable_mode = if expected.is_some() {
        0o700
            | (dst
                .symlink_metadata()
                .map_err(failure)?
                .permissions()
                .mode()
                & 0o055)
    } else {
        0o755
    };
    let mut input = File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(src)
        .map_err(failure)?;
    let meta = input.metadata().map_err(failure)?;
    if !meta.is_file() {
        return Err("AppImage 下载不是普通文件".into());
    }
    check_appimage_header(&mut input)?;
    input.rewind().map_err(failure)?;

    // Check the path using Linux directory handles. Never create directories
    // through links or under a target that cannot be proved safe.
    let ancestor = parent
        .ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .ok_or("没有可用目录")?;
    if parent.parent().is_none()
        || yezi_scanner::scan_dirs::is_protected_system_scan_dir(&parent.to_string_lossy())
        || crate::installer::plan::detect_external_pm(parent, None).is_some()
        || ["/usr", "/proc", "/dev", "/sys", "/run"]
            .iter()
            .any(|p| parent.starts_with(p))
        || (ancestor != Path::new("/") && single_file::checked_dir(ancestor).is_err())
    {
        return Err("AppImage 目录不可信".into());
    }
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC;
    let mut fd = openat(CWD, "/", flags, Mode::empty()).map_err(|e| e.to_string())?;
    for component in parent.components() {
        match component {
            Component::RootDir => (),
            Component::Normal(name) => {
                fd = match openat(&fd, name, flags, Mode::empty()) {
                    Ok(dir) => dir,
                    Err(e) if e == rustix::io::Errno::NOENT && expected.is_none() => {
                        mkdirat(&fd, name, Mode::from_raw_mode(0o700))
                            .map_err(|e| e.to_string())?;
                        openat(&fd, name, flags, Mode::empty()).map_err(|e| e.to_string())?
                    }
                    Err(e) => return Err(e.to_string()),
                };
            }
            _ => return Err("AppImage 目录包含不安全路径组件".into()),
        }
    }
    single_file::checked_dir(parent)?;
    if expected.is_none() {
        single_file::check_fresh_dir(parent, None)?;
    }
    let stage = crate::installer::protected::private_builder()
        .prefix(".yezi-appimage-stage-")
        .tempdir_in(parent)
        .map_err(failure)?;
    let staged = stage.path().join("image.AppImage");
    let mut output = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staged)
        .map_err(failure)?;
    let mut hash = Sha256::new();
    let mut data = [0; 65536];
    let mut input = input.take(meta.len().saturating_add(1));
    loop {
        let n = input.read(&mut data).map_err(failure)?;
        if n == 0 {
            break;
        }
        hash.update(&data[..n]);
        output.write_all(&data[..n]).map_err(failure)?;
    }
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha256) {
        return Err("AppImage 下载内容与校验值不符，未替换".into());
    }
    output
        .set_permissions(fs::Permissions::from_mode(executable_mode))
        .map_err(failure)?;
    output.sync_all().map_err(failure)?;
    drop(output);

    let proof = single_file::proof(&staged)?;
    check_target()?;
    let backup = if let Some(prior) = expected {
        let root = crate::installer::protected::private_builder()
            .prefix(".yezi-appimage-recovery-")
            .tempdir_in(parent)
            .map_err(failure)?;
        let backup = root.path().join("previous.AppImage");
        journal
            .prepare_switch(
                crate::installer::publication::Object::AppImage,
                dst,
                &staged,
                Some(&backup),
                dst,
            )
            .map_err(|e| e.to_string())?;
        // Keep recovery storage even if relocation reports an uncertain result
        // after its filesystem write.
        let _ = root.keep();
        relocate(dst, &backup, prior)
            .map_err(|e| format!("无法保全原 AppImage：{e}；恢复位置 {}", backup.display()))?;
        Some(backup)
    } else {
        single_file::check_fresh_dir(parent, Some(stage.path()))?;
        journal
            .prepare_switch(
                crate::installer::publication::Object::AppImage,
                dst,
                &staged,
                None,
                dst,
            )
            .map_err(|e| e.to_string())?;
        None
    };
    if let Err(err) = relocate(&staged, dst, &proof) {
        if journal.publication.is_some() {
            return Err(err.to_string());
        }
        if let (Some(backup), Some(prior)) = (&backup, expected) {
            if let Err(restore) = relocate(backup, dst, prior) {
                return Err(format!(
                    "AppImage 提交失败：{err}；恢复失败：{restore}；原件保留在 {}",
                    backup.display()
                ));
            }
        }
        return Err(format!("AppImage 提交失败：{err}"));
    }
    Ok((proof, backup))
}

#[cfg(target_os = "linux")]
pub(in crate::installer) async fn run_pkexec_package_installer(
    argv: &[String],
    tool_label: &str,
    pkg_kind: &str,
) -> crate::AppResult<InstallOutcome> {
    use tokio::io::AsyncReadExt;
    // PolicyKit owns the password dialog. Drain stderr even after reaching the
    // display limit so a verbose maintainer script cannot block dpkg.
    let (program, args) = argv.split_first().ok_or("缺少授权程序")?;
    use std::io::IsTerminal;
    let mut command = tokio::process::Command::new(program);
    command.args(args);
    #[cfg(feature = "deb-fixture")]
    if let Some(sandbox) = crate::installer::deb::sandbox::active() {
        let root = sandbox.root_path();
        command
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LC_ALL", "C")
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("xdg"))
            .current_dir(root.join("work"));
    }
    // A terminal Polkit agent must be able to display its own challenge.
    if !std::io::stderr().is_terminal() {
        command.stderr(std::process::Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|e| crate::AppError::new(format!("调起 pkexec {tool_label} 失败: {e}")))?;
    let mut detail = Vec::new();
    let status = if let Some(mut stderr) = child.stderr.take() {
        let mut drain = std::pin::pin!(async {
            let mut buffer = [0; 4096];
            while let Ok(n) = stderr.read(&mut buffer).await {
                if n == 0 {
                    break;
                }
                detail.extend_from_slice(&buffer[..n.min(4096 - detail.len())]);
            }
        });
        tokio::select! {
            _ = &mut drain => child.wait().await?,
            status = child.wait() => {
                // A daemon started by a package may inherit the pipe.
                let _=tokio::time::timeout(std::time::Duration::from_millis(200),drain).await;
                status?
            }
        }
    } else {
        child.wait().await?
    };
    let mut result = package_result(status.code(), tool_label, pkg_kind);
    if let Err(crate::AppError::PackageCommand { diagnostic, .. }) = &mut result {
        let reason = yezi_net::log_support::installer_diagnostic(&String::from_utf8_lossy(&detail));
        if !reason.is_empty() {
            diagnostic.push('\n');
            diagnostic.push_str(&reason);
        }
    }
    result
}

#[cfg(target_os = "linux")]
fn package_result(code: Option<i32>, tool: &str, kind: &str) -> crate::AppResult<InstallOutcome> {
    match code {
        Some(0) => Ok(InstallOutcome::Installed(format!("{kind} 包安装已完成"))),
        Some(126) => Err(crate::AppError::AuthorizationCancelled),
        code => Err(crate::AppError::PackageCommand {
            tool: tool.to_owned(),
            exit_code: code,
            diagnostic: match code {
                Some(127) => "系统未授予权限或无法启动工具，请检查系统授权服务",
                Some(_) => "请用系统包管理器检查依赖和安装状态",
                None => "进程未报告退出码，请检查安装状态",
            }
            .to_owned(),
        }),
    }
}

#[cfg(target_os = "linux")]
pub async fn install_deb(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    #[cfg(feature = "deb-fixture")]
    if let Some(fixture) = crate::installer::deb::sandbox::active() {
        let args = fixture.install_args(installer_path)?;
        return run_pkexec_package_installer(&args, "dpkg", "deb").await;
    }
    let argv = deb_install_argv(installer_path);
    run_pkexec_package_installer(&argv, "dpkg", "deb").await
}

#[cfg(any(test, target_os = "linux"))]
#[derive(Debug, PartialEq, Eq)]
struct RpmIdentity {
    name: String,
    epoch: u64,
    version: String,
    release: String,
    arch: String,
}

#[cfg(any(test, target_os = "linux"))]
impl RpmIdentity {
    fn from_query(code: Option<i32>, raw: &str) -> Option<Self> {
        if code != Some(0) {
            return None;
        }
        let mut fields = raw.trim_end_matches('\n').split('\t');
        let token = |v: &str| {
            !v.is_empty()
                && !v.starts_with('-')
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_+~^".contains(&b))
        };
        let name = fields.next()?.to_owned();
        let epoch = fields.next()?.parse().ok()?;
        let version = fields.next()?.to_owned();
        let release = fields.next()?.to_owned();
        let arch = fields.next()?.to_owned();
        if fields.next().is_some()
            || [&name, &version, &release, &arch]
                .into_iter()
                .any(|v| !token(v))
        {
            return None;
        }
        Some(Self {
            name,
            epoch,
            version,
            release,
            arch,
        })
    }
}

#[test]
fn rpm_readback_requires_one_exact_epoch_version_release_and_architecture() {
    let desired = RpmIdentity::from_query(Some(0), "sample\t2\t1.0\t3.fc40\tnoarch\n").unwrap();
    for wrong in [
        "sample\t1\t1.0\t3.fc40\tnoarch",
        "sample\t2\t1.0\t2.fc40\tnoarch",
        "sample\t2\t1.0\t3.fc40\tx86_64",
    ] {
        assert_ne!(
            RpmIdentity::from_query(Some(0), wrong).as_ref(),
            Some(&desired)
        );
    }
    assert!(RpmIdentity::from_query(Some(1), "").is_none());
    assert!(RpmIdentity::from_query(
        Some(0),
        "sample\t2\t1.0\t3\tnoarch\nsample\t2\t2.0\t4\tnoarch\n"
    )
    .is_none());
}

#[cfg(target_os = "linux")]
mod rpm_native;
#[cfg(all(feature = "deb-fixture", target_os = "linux"))]
pub use rpm_native::fixture as rpm_fixture;
#[cfg(target_os = "linux")]
#[doc(hidden)]
pub use rpm_native::RpmInventory;
#[cfg(target_os = "linux")]
pub(in crate::installer) use rpm_native::{
    rpm_archive_evidence, rpm_candidates, rpm_inventory, rpm_owner_evidence,
};
#[cfg(target_os = "linux")]
pub async fn install_rpm(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    use crate::installer::run_blocking;
    use rpm_native::FORMAT;
    let target = installer_path.to_owned();
    let (db, identity, flag) = run_blocking(move || -> Result<_, String> {
        let db = rpm_native::database()?;
        let id = rpm_native::archive(&db, &target).ok_or("无法读取唯一的 RPM 包身份")?;
        let action = rpm_native::install_mode(&db, &target, &id)?;
        Ok((db, id, action.flag()))
    })
    .await??;
    let argv = rpm_install_argv(installer_path, &db, flag);
    let outcome = run_pkexec_package_installer(&argv, "rpm", "rpm").await?;
    let confirmed = run_blocking(move || {
        let name_arch = format!("{}.{}", identity.name, identity.arch);
        rpm_native::query(&db, &["-q", "--qf", FORMAT, "--", &name_arch])
            .ok()
            .and_then(|o| RpmIdentity::from_query(o.code, &o.stdout))
            .as_ref()
            == Some(&identity)
    })
    .await?;
    if !confirmed {
        return Err(crate::AppError::InstallNeedsVerification);
    }
    Ok(outcome)
}

/// Bound RPM package identity shown in the uninstall preview and verified at erase time.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::installer) struct RpmEraseTarget {
    pub nevra: String,
    pub instance: String,
}

#[cfg(target_os = "linux")]
impl RpmEraseTarget {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| format!("{}\t{}", self.nevra, self.instance))
    }

    pub fn decode(raw: &str) -> Option<Self> {
        if let Ok(parsed) = serde_json::from_str::<Self>(raw) {
            return Some(parsed);
        }
        let (nevra, instance) = raw.split_once('\t')?;
        Some(Self {
            nevra: nevra.to_owned(),
            instance: instance.to_owned(),
        })
    }
}

/// Binds the uninstall preview to the package that owns the program now.
#[cfg(target_os = "linux")]
pub(in crate::installer) async fn rpm_erase_preview(
    path: &str,
) -> crate::AppResult<RpmEraseTarget> {
    let path = std::path::PathBuf::from(path.trim_matches('"'));
    // A package can remain installed after an upgrade removes its launcher.
    // Never ask rpm -qf to interpret an empty or relative entry.
    if !path.is_absolute() {
        return Err("无法核实 RPM 程序入口，请使用系统软件包管理器".into());
    }
    let (nevra, instance) = crate::installer::run_blocking(move || {
        let db = rpm_native::database()?;
        rpm_native::erase_target(&db, &path)
    })
    .await??;
    Ok(RpmEraseTarget { nevra, instance })
}

/// `Some(false)`: authorization was cancelled. `None`: rpm reported success
/// but the package is still recorded, so the result needs a manual check.
#[cfg(target_os = "linux")]
pub(in crate::installer) async fn erase_rpm(
    path: &str,
    expected: &str,
) -> crate::AppResult<Option<bool>> {
    use crate::installer::run_blocking;
    let Some(expected_target) = RpmEraseTarget::decode(expected) else {
        return Err("软件包或安装记录已改变，确认已失效".into());
    };
    if rpm_erase_preview(path).await? != expected_target {
        return Err("软件包或安装记录已改变，确认已失效".into());
    }
    let nevra = expected_target.nevra;
    let db = run_blocking(rpm_native::database).await??;
    match run_pkexec_package_installer(&rpm_erase_argv(&nevra, &db), "rpm", "rpm").await {
        Ok(_) => {}
        Err(crate::AppError::AuthorizationCancelled) => return Ok(Some(false)),
        Err(error) => return Err(error),
    }
    let gone = run_blocking(move || rpm_native::installed(&db, &nevra)).await?;
    Ok((gone == Some(false)).then_some(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn package_runner_preserves_the_system_authorization_result() {
        // Stand in for the authorization program without ever requesting privileges.
        let invoke = |code: i32| async move {
            let argv = [
                "/bin/sh".into(),
                "-c".into(),
                format!("echo diagnostic >&2; exit {code}"),
            ];
            run_pkexec_package_installer(&argv, "dpkg", "deb").await
        };
        assert!(matches!(
            invoke(126).await,
            Err(crate::AppError::AuthorizationCancelled)
        ));
        assert!(invoke(0).await.is_ok());
        let missing = run_pkexec_package_installer(
            &["/nonexistent-yezi-test-authorization".into()],
            "dpkg",
            "deb",
        )
        .await
        .unwrap_err();
        assert!(!missing.is_cancelled());
        let signaled = run_pkexec_package_installer(
            &["/bin/sh".into(), "-c".into(), "kill -TERM $$".into()],
            "dpkg",
            "deb",
        )
        .await
        .unwrap_err();
        assert!(matches!(signaled, crate::AppError::PackageCommand {
            ref tool, exit_code: None, ref diagnostic
        } if tool == "dpkg" && !diagnostic.is_empty()));
        for code in [1, 2, 127] {
            let err = invoke(code).await.unwrap_err();
            assert!(!err.is_cancelled());
            if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
                assert!(err.to_string().contains("diagnostic"));
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn bounded_diagnostic_drain_does_not_wait_for_an_inherited_pipe() {
        if std::io::IsTerminal::is_terminal(&std::io::stderr()) {
            return;
        }
        let argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            "head -c 131072 /dev/zero >&2; sleep 4 >&2 & exit 1".into(),
        ];
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            run_pkexec_package_installer(&argv, "dpkg", "deb"),
        )
        .await
        .expect("must not wait for descendant stderr")
        .unwrap_err();
        assert!(result.to_string().chars().count() < 1000);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pkexec_only_reports_dismissed_authorization_as_cancellation() {
        for (tool, kind) in [("dpkg", "deb"), ("rpm", "rpm")] {
            assert!(package_result(Some(0), tool, kind).is_ok());
            assert!(package_result(Some(126), tool, kind)
                .unwrap_err()
                .is_cancelled());
            for code in [Some(127), Some(1), Some(2), None] {
                assert!(!package_result(code, tool, kind).unwrap_err().is_cancelled());
            }
        }
    }

    #[test]
    fn rpm_argvs_install_or_upgrade_and_query_argvs_match() {
        assert_eq!(
            rpm_install_argv(Path::new("/tmp/app.rpm"), Path::new("/var/lib/rpm"), "-U")[6],
            "-U"
        );
        assert_eq!(
            rpm_install_argv(Path::new("/tmp/app.rpm"), Path::new("/var/lib/rpm"), "-i"),
            vec![
                "/usr/bin/pkexec",
                "/usr/bin/rpm",
                "--root",
                "/",
                "--dbpath",
                "/var/lib/rpm",
                "-i",
                "--",
                "/tmp/app.rpm"
            ]
        );
        assert_eq!(
            dpkg_query_version_argv("obsidian"),
            vec![
                "/usr/bin/dpkg-query",
                "-W",
                "-f=${Version}",
                "--",
                "obsidian"
            ]
        );
        assert_eq!(
            rpm_query_version_argv("obsidian"),
            vec!["/usr/bin/rpm", "-q", "--qf", "%{VERSION}", "--", "obsidian"]
        );
    }

    #[cfg(target_os = "linux")]
    fn image(path: &Path, payload: u8) -> String {
        use sha2::{Digest, Sha256};
        let bytes = image_fixture(payload);
        std::fs::write(path, &bytes).unwrap();
        hex::encode(Sha256::digest(bytes))
    }

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn appimage_checks_program_headers_and_target_on_both_64_bit_architectures() {
        use std::io::Cursor;
        use yezi_assets::DetectedArch::{Aarch64, X86_64};
        let mut elf = image_fixture(0);
        for (host, machine, other) in [(X86_64, 62u16, Aarch64), (Aarch64, 183, X86_64)] {
            elf[18..20].copy_from_slice(&machine.to_le_bytes());
            assert!(appimage_header_for(&mut Cursor::new(&elf), host).is_ok());
            assert!(appimage_header_for(&mut Cursor::new(&elf), other).is_err());
            assert!(appimage_header_for(&mut Cursor::new(&elf[..64]), host).is_err());
            let mut wrong_endian = elf.clone();
            wrong_endian[5] = 2;
            assert!(appimage_header_for(&mut Cursor::new(wrong_endian), host).is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn lifecycle_guard_appimage_rejects_late_directory_occupants() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("acme-tool");
        std::fs::create_dir(&dir).unwrap();
        let src = tmp.path().join("source.AppImage");
        let sha = image(&src, 1);
        let dst = dir.join("tool.AppImage");
        std::fs::write(dir.join("settings.ini"), b"user").unwrap();
        assert!(place_appimage(
            &src,
            &dst,
            None,
            &sha,
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert!(!dst.exists());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fresh_appimage_may_not_replace_an_occupied_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("source.AppImage");
        let dst = temp.path().join("destination.AppImage");
        let sha = image(&src, 1);
        std::fs::write(&dst, b"not our file").unwrap();
        assert!(place_appimage(
            &src,
            &dst,
            None,
            &sha,
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"not our file");
        std::fs::remove_file(&dst).unwrap();
        symlink("absent", &dst).unwrap();
        assert!(place_appimage(
            &src,
            &dst,
            None,
            &sha,
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert_eq!(std::fs::read_link(&dst).unwrap(), Path::new("absent"));
        std::fs::remove_file(&dst).unwrap();
        assert!(place_appimage(
            &src,
            &dst,
            None,
            &"f".repeat(64),
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert!(!dst.exists());
        let not_image = [0u8; 64];
        std::fs::write(&src, not_image).unwrap();
        use sha2::{Digest, Sha256};
        let invalid_sha = hex::encode(Sha256::digest(not_image));
        assert!(place_appimage(
            &src,
            &dst,
            None,
            &invalid_sha,
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert!(!dst.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn place_appimage_binds_old_object_and_preserves_the_backup() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Obsidian-1.7.AppImage");
        let dst = dir.path().join("installed/Obsidian.AppImage");
        let sha = image(&src, 1);
        let (_, backup) = place_appimage(
            &src,
            &dst,
            None,
            &sha,
            &crate::installer::review::Previous::fixture(),
        )
        .unwrap();
        assert!(backup.is_none());
        let mode = dst.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o750)).unwrap();
        let proof = crate::installer::single_file::proof(&dst).unwrap();
        let sha2 = image(&src, 2);
        assert!(place_appimage(
            &src,
            &dst,
            Some("wrong"),
            &sha2,
            &crate::installer::review::Previous::fixture()
        )
        .is_err());
        assert_eq!(*std::fs::read(&dst).unwrap().last().unwrap(), 1);
        let (proof2, backup) = place_appimage(
            &src,
            &dst,
            Some(&proof),
            &sha2,
            &crate::installer::review::Previous::fixture(),
        )
        .unwrap();
        assert_ne!(proof2, proof);
        assert_eq!(dst.metadata().unwrap().permissions().mode() & 0o7777, 0o750);
        assert_eq!(*std::fs::read(&dst).unwrap().last().unwrap(), 2);
        assert_eq!(*std::fs::read(backup.unwrap()).unwrap().last().unwrap(), 1);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_failed_publication_restores_previous_bytes_and_leaves_neighbors() {
        use crate::installer::{protected::relocate, review::Previous, single_file};
        use std::{fs, os::unix::fs::PermissionsExt};

        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("download.AppImage");
        let target = tmp.path().join("Tool.AppImage");
        let neighbor = tmp.path().join("settings.txt");
        fs::write(&neighbor, b"user configuration").unwrap();
        image(&target, 1);
        fs::set_permissions(&target, fs::Permissions::from_mode(0o750)).unwrap();
        let proof = single_file::proof(&target).unwrap();
        let previous = fs::read(&target).unwrap();
        let sha256 = image(&source, 2);
        let mut moves = 0;
        let error = place_appimage_with(
            &source,
            &target,
            Some(&proof),
            &sha256,
            &Previous::fixture(),
            |from, to, expected| {
                moves += 1;
                if moves == 2 {
                    assert_eq!(to, target);
                    assert!(!target.exists(), "old file must already be backed up");
                    return Err(std::io::Error::other("fixture: publication I/O failure").into());
                }
                relocate(from, to, expected)
            },
        )
        .unwrap_err();
        assert!(error.contains("publication I/O failure"));
        assert_eq!(moves, 3);
        assert_eq!(fs::read(&target).unwrap(), previous);
        assert_eq!(
            target.metadata().unwrap().permissions().mode() & 0o777,
            0o750
        );
        assert_eq!(fs::read(&neighbor).unwrap(), b"user configuration");
    }

    #[cfg(target_os = "linux")]
    use crate::installer::{
        deb::{Manager, Ownership, Ownership::*},
        AssetKind,
    };

    #[cfg(target_os = "linux")]
    #[test]
    fn package_lookup_errors_and_conflicting_owners_do_not_allow_external_removal() {
        let lookup = |deb: Ownership, rpm: Ownership| {
            package_owner(
                "/opt/fixture",
                move |_, mgr| match mgr {
                    Manager::Deb => deb.clone(),
                    Manager::Rpm => rpm.clone(),
                },
                |_| Some("2.1".to_owned()),
            )
        };
        assert_eq!(lookup(Unowned, Unowned), None);
        assert_eq!(lookup(Unknown, Unowned), Some(None));
        assert_eq!(lookup(Unowned, Unknown), Some(None));
        assert_eq!(lookup(Owned("fixture".into()), Unknown), Some(None));
        assert_eq!(
            lookup(Owned("fixture".into()), Owned("1.0".into())),
            Some(None)
        );
        assert!(
            matches!(lookup(Owned("fixture".into()),Unowned),Some(Some((AssetKind::Deb,Some(v)))) if v=="2.1")
        );
        assert!(
            matches!(lookup(Unowned,Owned("1.0".into())),Some(Some((AssetKind::Rpm,Some(v)))) if v=="1.0")
        );
    }
}
