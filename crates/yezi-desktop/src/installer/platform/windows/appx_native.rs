//! Microsoft Appx packaging/WinRT APIs. Current-user main applications
//! (including multi-entry packages) with a manifest-declared executable are
//! supported. No registry guesses.
use std::{
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};
use windows::{
    core::{w, HSTRING, PCWSTR, PWSTR},
    ApplicationModel::{Package, PackageSignatureKind},
    Foundation::{Metadata::ApiInformation, Uri},
    Management::Deployment::{DeploymentOptions, PackageManager, PackageTypes},
    Win32::{
        Storage::Packaging::Appx::*,
        System::{Com::*, WinRT::*},
        UI::Shell::SHCreateStreamOnFileEx,
    },
};

pub(in crate::installer) struct Member {
    pub full: String,
    pub aumid: String,
    pub executable: PathBuf,
}
pub(in crate::installer) struct Manifest {
    pub family: String,
    pub publisher: String,
    pub members: Vec<Member>,
}
pub(in crate::installer) struct Registered {
    pub family: String,
    pub publisher: String,
    pub full: String,
    pub aumid: String,
    pub entry: PathBuf,
    pub version: String,
}

fn standard_user() -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    // Read the current token only; this code never changes it or requests elevation.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let expected = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            expected,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && size == expected && elevation.TokenIsElevated == 0
    }
}
struct Apartment;
impl Apartment {
    fn initialize(mode: RO_INIT_TYPE) -> Option<Self> {
        // windows-rs caches agile activation factories for the process lifetime.
        // Keep the MTA alive for as long as those pointers can be reused, even
        // after the last worker balances its own RoInitialize.
        static MTA: std::sync::OnceLock<Option<CO_MTA_USAGE_COOKIE>> = std::sync::OnceLock::new();
        MTA.get_or_init(|| unsafe { CoIncrementMTAUsage() }.ok())
            .as_ref()?;
        unsafe { RoInitialize(mode) }.ok()?;
        Some(Self)
    }

    fn open() -> Option<Self> {
        // Called on blocking workers. Do not change a preexisting STA.
        Self::initialize(RO_INIT_MULTITHREADED)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(in crate::installer) fn available() -> bool {
    standard_user() && deployment_api_available()
}

fn deployment_api_available() -> bool {
    // Detail cards can be projected on an already initialized UI STA. The
    // capability probe is synchronous and never waits for a deployment there.
    let Some(_apt) = Apartment::open().or_else(|| Apartment::initialize(RO_INIT_SINGLETHREADED))
    else {
        return false;
    };
    ApiInformation::IsMethodPresent(
        &HSTRING::from("Windows.Management.Deployment.PackageManager"),
        &HSTRING::from("RequestAddPackageAsync"),
    )
    .unwrap_or(false)
        && PackageManager::new().is_ok()
}

#[test]
fn deployment_probe_survives_worker_apartment_teardown() {
    let probe = || std::thread::spawn(deployment_api_available).join().unwrap();
    assert_eq!(probe(), probe());
}

fn text(s: PWSTR) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // Appx manifest Get* string outputs are NUL-terminated CoTaskMem allocations.
    let value = unsafe { s.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(s.0.cast())) };
    value.filter(|v| !v.is_empty() && v.len() <= 2048)
}
fn stream(path: &Path) -> Option<IStream> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        SHCreateStreamOnFileEx(
            PCWSTR(path.as_ptr()),
            STGM_SHARE_DENY_WRITE.0,
            0,
            false,
            None,
        )
    }
    .ok()
}
fn ordinary_exe(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if name.contains([':', '$', '%'])
        || !p.extension()?.eq_ignore_ascii_case("exe")
        || !p.components().all(|v| matches!(v, Component::Normal(_)))
    {
        return None;
    }
    Some(p.to_owned())
}
fn select_primary_app_entry<I>(entries: I) -> Option<(String, PathBuf)>
where
    I: IntoIterator<Item = (String, PathBuf, bool)>,
{
    let mut primary = None;
    let mut fallback = None;
    for (aumid, executable, hidden) in entries {
        if !hidden && primary.is_none() {
            primary = Some((aumid, executable));
        } else if fallback.is_none() {
            fallback = Some((aumid, executable));
        }
    }
    primary.or(fallback)
}

unsafe fn read_member(reader: &IAppxManifestReader) -> Option<(String, String, Member)> {
    let id = reader.GetPackageId().ok()?;
    let family = text(id.GetPackageFamilyName().ok()?)?;
    let publisher = text(id.GetPublisher().ok()?)?;
    let full = text(id.GetPackageFullName().ok()?)?;
    let apps = reader.GetApplications().ok()?;
    let mut candidates = Vec::new();
    let mut count = 0;
    while apps.GetHasCurrent().ok()?.as_bool() {
        count += 1;
        if count > 64 {
            break;
        }
        if let Ok(app) = apps.GetCurrent() {
            if let (Some(aumid), Some(exe_str)) = (
                app.GetAppUserModelId().ok().and_then(text),
                app.GetStringValue(w!("Executable")).ok().and_then(text),
            ) {
                if let Some(executable) = ordinary_exe(&exe_str) {
                    let hidden = app
                        .GetStringValue(w!("AppListEntry"))
                        .ok()
                        .and_then(text)
                        .is_some_and(|v| v.eq_ignore_ascii_case("none"));
                    candidates.push((aumid, executable, hidden));
                }
            }
        }
        if !apps.MoveNext().ok()?.as_bool() {
            break;
        }
    }
    let (aumid, executable) = select_primary_app_entry(candidates)?;
    Some((
        family,
        publisher,
        Member {
            full,
            aumid,
            executable,
        },
    ))
}

pub(in crate::installer) fn inspect(path: &Path) -> Option<Manifest> {
    let _apt = Apartment::open()?;
    let input = stream(path)?;
    // All reader interfaces below are created by the Windows COM runtime.
    // Nothing from a package is installed or loaded by manifest inspection.
    unsafe {
        let factory: IAppxFactory =
            CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bundle = path
            .extension()?
            .to_str()?
            .to_ascii_lowercase()
            .ends_with("bundle");
        if !bundle {
            let package = factory.CreatePackageReader(&input).ok()?;
            package
                .GetFootprintFile(APPX_FOOTPRINT_FILE_TYPE_SIGNATURE)
                .ok()?;
            let (family, publisher, member) = read_member(&package.GetManifest().ok()?)?;
            return Some(Manifest {
                family,
                publisher,
                members: vec![member],
            });
        }
        let bf: IAppxBundleFactory =
            CoCreateInstance(&AppxBundleFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let b = bf.CreateBundleReader(&input).ok()?;
        b.GetFootprintFile(APPX_BUNDLE_FOOTPRINT_FILE_TYPE_SIGNATURE)
            .ok()?;
        let manifest = b.GetManifest().ok()?;
        let id = manifest.GetPackageId().ok()?;
        let family = text(id.GetPackageFamilyName().ok()?)?;
        let publisher = text(id.GetPublisher().ok()?)?;
        let list = manifest.GetPackageInfoItems().ok()?;
        let mut members = vec![];
        let mut count = 0;
        while list.GetHasCurrent().ok()?.as_bool() {
            count += 1;
            if count > 128 {
                return None;
            }
            let info = list.GetCurrent().ok()?;
            // Flat bundles pointing to separate files are not a sealed download.
            let name = HSTRING::from(text(info.GetFileName().ok()?)?);
            let offset = info.GetOffset().ok()?;
            let size = info.GetSize().ok()?;
            if size == 0 || offset == 0 || offset.checked_add(size)? > path.metadata().ok()?.len() {
                return None;
            }
            let payload = b.GetPayloadPackage(&name).ok()?;
            if info.GetPackageType().ok()? == APPX_BUNDLE_PAYLOAD_PACKAGE_TYPE_APPLICATION {
                let p = factory
                    .CreatePackageReader(&payload.GetStream().ok()?)
                    .ok()?;
                let (f, p, m) = read_member(&p.GetManifest().ok()?)?;
                let listed = text(info.GetPackageId().ok()?.GetPackageFullName().ok()?)?;
                if f != family
                    || p != publisher
                    || m.full != listed
                    || members.iter().any(|old: &Member| old.full == m.full)
                {
                    return None;
                }
                members.push(m);
            }
            let _ = list.MoveNext().ok()?;
        }
        (!members.is_empty()).then_some(Manifest {
            family,
            publisher,
            members,
        })
    }
}

fn registered(package: &Package) -> Option<Registered> {
    if package.IsDevelopmentMode().ok()?
        || package.SignatureKind().ok()? == PackageSignatureKind::None
        || !package.Status().ok()?.VerifyIsOK().ok()?
        || package.IsFramework().ok()?
        || package.IsResourcePackage().ok()?
        || package.IsBundle().ok()?
    {
        return None;
    }
    let id = package.Id().ok()?;
    let root = crate::installer::paths::canonical(&PathBuf::from(
        package
            .InstalledLocation()
            .ok()?
            .Path()
            .ok()?
            .to_os_string(),
    ))
    .ok()?;
    let manifest = root.join("AppxManifest.xml");
    let (family, publisher, member) = unsafe {
        let factory: IAppxFactory =
            CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        read_member(&factory.CreateManifestReader(&stream(&manifest)?).ok()?)?
    };
    if id.FullName().ok()? != member.full
        || id.FamilyName().ok()? != family
        || id.Publisher().ok()? != publisher
    {
        return None;
    }
    let entry = crate::installer::paths::canonical(&root.join(member.executable)).ok()?;
    if !entry.starts_with(&root) || !entry.is_file() {
        return None;
    }
    let v = id.Version().ok()?;
    Some(Registered {
        family,
        publisher,
        full: member.full,
        aumid: member.aumid,
        entry,
        version: format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision),
    })
}

pub(in crate::installer) fn current(family: &str) -> Option<Vec<Registered>> {
    let _apt = Apartment::open()?;
    let rows = PackageManager::new()
        .ok()?
        .FindPackagesByUserSecurityIdPackageFamilyNameWithPackageTypes(
            &HSTRING::new(),
            &HSTRING::from(family),
            PackageTypes::Main,
        )
        .ok()?;
    let iter = rows.First().ok()?;
    let mut result = vec![];
    while iter.HasCurrent().ok()? {
        if result.len() >= 16 {
            return None;
        }
        let p = registered(&iter.Current().ok()?)?;
        if p.family != family {
            return None;
        }
        result.push(p);
        iter.MoveNext().ok()?;
    }
    Some(result)
}

#[derive(Debug)]
pub(in crate::installer) enum RequestError {
    NotStarted(String),
    Cancelled,
    Rejected(String),
    Unknown,
}

fn deployment_error(code: windows::core::HRESULT) -> RequestError {
    use windows::Win32::Foundation::{
        CERT_E_UNTRUSTEDROOT, ERROR_CANCELLED, ERROR_DEPLOYMENT_BLOCKED_BY_POLICY,
        ERROR_INSTALL_CANCEL, ERROR_INSTALL_REJECTED, E_ACCESSDENIED, TRUST_E_BAD_DIGEST,
        TRUST_E_NOSIGNATURE,
    };
    let win =
        |err: windows::Win32::Foundation::WIN32_ERROR| windows::core::HRESULT::from_win32(err.0);
    if [win(ERROR_CANCELLED), win(ERROR_INSTALL_CANCEL)].contains(&code) {
        RequestError::Cancelled
    } else if [
        E_ACCESSDENIED,
        win(ERROR_DEPLOYMENT_BLOCKED_BY_POLICY),
        win(ERROR_INSTALL_REJECTED),
        CERT_E_UNTRUSTEDROOT,
        TRUST_E_NOSIGNATURE,
        TRUST_E_BAD_DIGEST,
    ]
    .contains(&code)
    {
        RequestError::Rejected(format!(
            "Windows 拒绝部署此应用包（0x{:08X}），请检查签名、权限和系统策略",
            code.0 as u32
        ))
    } else {
        RequestError::Unknown
    }
}

/// No optional, remote, development, force-update, trust or shutdown switches.
/// A failure to read an operation is not a terminal deployment decision.
pub(in crate::installer) fn request(uri: &str) -> Result<(), RequestError> {
    use windows::Foundation::AsyncStatus;
    if !standard_user() {
        return Err(RequestError::NotStarted(
            "请以普通用户身份使用 Windows 应用包部署".into(),
        ));
    }
    let _apt =
        Apartment::open().ok_or_else(|| RequestError::NotStarted("Windows 包服务不可用".into()))?;
    let uri = Uri::CreateUri(&HSTRING::from(uri))
        .map_err(|_| RequestError::NotStarted("不是本地应用包地址".into()))?;
    let manager = PackageManager::new()
        .map_err(|_| RequestError::NotStarted("Windows 包服务不可用".into()))?;
    let op = manager
        .RequestAddPackageAsync(&uri, None, DeploymentOptions::None, None, None, None)
        .map_err(|e| deployment_error(e.code()))?;
    match op.get() {
        Ok(result) => result
            .ExtendedErrorCode()
            .map_err(|_| RequestError::Unknown)?
            .ok()
            .map_err(|e| deployment_error(e.code())),
        Err(_) => match op.Status() {
            Ok(AsyncStatus::Canceled) => Err(RequestError::Cancelled),
            Ok(AsyncStatus::Error) => Err(op
                .ErrorCode()
                .map_or(RequestError::Unknown, deployment_error)),
            _ => Err(RequestError::Unknown),
        },
    }
}

/// Activate the exact OS app-list entry; this never runs a package EXE directly.
pub(in crate::installer) fn launch(
    family: &str,
    publisher: &str,
    full: &str,
    id: &str,
    path: &Path,
) -> Result<(), String> {
    let _apt = Apartment::open().ok_or("Windows 包服务不可用")?;
    let path =
        crate::installer::paths::canonical(path).map_err(|_| "找不到登记的 Windows 应用入口")?;
    let run = || -> Option<bool> {
        let manager = PackageManager::new().ok()?;
        let package = manager
            .FindPackageByUserSecurityIdPackageFullName(&HSTRING::new(), &HSTRING::from(full))
            .ok()?;
        let obs = registered(&package)?;
        if obs.family != family
            || obs.publisher != publisher
            || obs.full != full
            || obs.aumid != id
            || obs.entry != path
        {
            return None;
        }
        let apps = package.GetAppListEntriesAsync().ok()?.get().ok()?;
        let count = apps.Size().ok()?.min(64);
        let mut matched = None;
        for i in 0..count {
            let app = apps.GetAt(i).ok()?;
            if app.AppUserModelId().ok()? == id {
                matched = Some(app);
                break;
            }
        }
        matched?.LaunchAsync().ok()?.get().ok()
    };
    if run() == Some(true) {
        Ok(())
    } else {
        Err("Windows 未能激活原注册应用；请检查「开始」菜单中的应用".into())
    }
}

#[test]
fn multi_entry_appx_prefers_first_visible_application_and_falls_back_to_hidden() {
    let chosen = select_primary_app_entry([
        ("Pkg!Helper".into(), PathBuf::from("helper.exe"), true),
        ("Pkg!App".into(), PathBuf::from("terminal.exe"), false),
        ("Pkg!Cli".into(), PathBuf::from("wt.exe"), false),
    ]);
    assert_eq!(
        chosen,
        Some(("Pkg!App".into(), PathBuf::from("terminal.exe")))
    );

    let only_hidden =
        select_primary_app_entry([("Pkg!Hidden".into(), PathBuf::from("daemon.exe"), true)]);
    assert_eq!(
        only_hidden,
        Some(("Pkg!Hidden".into(), PathBuf::from("daemon.exe")))
    );
    assert_eq!(select_primary_app_entry([]), None);
}
