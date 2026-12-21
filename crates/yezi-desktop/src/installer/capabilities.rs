//! Read-only preflight. One snapshot per detail request, a fresh one per install.
//! The package, instance and authorization are still checked by the installer.
use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
use yezi_model::models::{ActionAvailability as A, ReleaseActions, ReleaseAsset};
use yezi_model::AssetKind;

#[derive(Debug, Default)]
pub struct InstallEnvironment {
    pub windows_app_deployment: bool,
    pub deb_tools: bool,
    pub rpm_tool: bool,
    #[cfg(feature = "deb-fixture")]
    pub private_rpm_transactions: bool,
    pub pkexec: bool,
    pub deb_removal_helper: bool,
    pub foreign_deb_arches: Vec<String>,
}

pub type EnvironmentProbe = Box<dyn FnOnce() -> InstallEnvironment + Send>;

pub(super) fn local_probe() -> EnvironmentProbe {
    // Snapshot the selecting shell's channel before crossing to the worker.
    let channel = yezi_net::config::active_process_app_config().channel;
    Box::new(move || InstallEnvironment::local_for(channel))
}

pub async fn for_host(state: &dyn super::InstallerHost) -> crate::AppResult<InstallEnvironment> {
    super::run_blocking(state.install_environment_probe()).await
}

pub(super) const WINDOWS_APP_INSTALLER_REQUIRED: &str =
    "YeZi 无法核实此 Windows 应用包的注册和部署结果，请仅下载，再由 Windows 应用安装程序手动安装";

pub(super) fn is_windows_app_package(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["msix", "msixbundle", "appx", "appxbundle"]
                .iter()
                .any(|format| ext.eq_ignore_ascii_case(format))
        })
}

fn advertised_windows_app_package(asset: &ReleaseAsset) -> bool {
    use std::path::Path;
    is_windows_app_package(Path::new(&asset.name))
        || reqwest::Url::parse(&asset.download_url)
            .ok()
            .and_then(|url| url.path_segments()?.next_back().map(str::to_owned))
            .and_then(|leaf| urlencoding::decode(&leaf).ok().map(|s| s.into_owned()))
            .is_some_and(|leaf| is_windows_app_package(Path::new(&leaf)))
}

pub(super) const RPM_SYSTEM_UPDATE: &str =
    "请用系统包管理器更新此 RPM；你可以先下载。当前环境缺少 rpm 或 pkexec，YeZi 无法直接执行系统包更新";

impl InstallEnvironment {
    /// `pkexec rpm -U` replaces the bound package; rpm itself refuses a
    /// downgrade, and the result is read back by name, version and arch.
    pub fn permits_bound_rpm_update(&self) -> bool {
        #[cfg(feature = "deb-fixture")]
        {
            self.private_rpm_transactions
        }
        #[cfg(not(feature = "deb-fixture"))]
        {
            self.rpm_tool && self.pkexec
        }
    }
    pub fn project_bound_rpm(&self, detail: &mut yezi_model::models::AppDetail) {
        if self.permits_bound_rpm_update() {
            return;
        }
        for asset in &mut detail.releases {
            if let Some(actions) = &mut asset.actions {
                actions.install = A::RequiresSystemRpmUpdate;
                actions.update = A::RequiresSystemRpmUpdate;
                asset.recommended = false;
            }
        }
    }

    /// Detail readback projects a fresh, local decision; this is not persisted or accepted from feeds.
    pub fn project(&self, detail: &mut yezi_model::models::AppDetail, host: TargetHost) {
        for asset in &mut detail.releases {
            asset.actions = Some(self.actions(asset, host));
        }
        let eligible: Vec<_> = detail
            .releases
            .iter()
            .filter(|a| {
                a.actions
                    .is_some_and(|actions| actions.install.can_attempt())
            })
            .cloned()
            .collect();
        let recommended =
            yezi_assets::select_best_asset_for_repo_and_host(&eligible, &detail.core.repo, host)
                .map(|a| &a.name);
        for asset in &mut detail.releases {
            asset.recommended = recommended == Some(&asset.name);
        }
    }

    pub fn local() -> Self {
        Self::local_for(yezi_net::config::active_process_app_config().channel)
    }

    pub(super) fn local_for(_channel: yezi_model::ReleaseChannel) -> Self {
        #[cfg(target_os = "linux")]
        {
            let tool = |p| super::deb::system::trusted(p, true).is_ok();
            let guard = match _channel {
                yezi_model::ReleaseChannel::Stable => "/usr/libexec/yezi-deb-guard",
                yezi_model::ReleaseChannel::Preview => "/usr/libexec/yezi-deb-guard-preview",
            };
            use std::os::unix::fs::PermissionsExt;
            let foreign_deb_arches = std::fs::read_to_string("/var/lib/dpkg/arch")
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect();
            Self {
                windows_app_deployment: false,
                deb_tools: ["/usr/bin/dpkg", "/usr/bin/dpkg-deb", "/usr/bin/dpkg-query"]
                    .into_iter()
                    .all(tool),
                #[cfg(feature = "deb-fixture")]
                private_rpm_transactions: false,
                rpm_tool: tool("/usr/bin/rpm"),
                pkexec: tool("/usr/bin/pkexec"),
                deb_removal_helper: super::deb::system::trusted(guard, true)
                    .is_ok_and(|m| m.permissions().mode() & 0o6000 == 0),
                foreign_deb_arches,
            }
        }
        #[cfg(windows)]
        {
            Self {
                windows_app_deployment: super::platform::windows::appx_native::available(),
                ..Self::default()
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Self::default()
    }

    pub fn actions(&self, a: &ReleaseAsset, host: TargetHost) -> ReleaseActions {
        use AssetKind::*;
        let kind = AssetKind::from_str_opt(&a.kind);
        let os = host.os;
        let recognized = matches!(
            (os, &kind),
            (DetectedOs::Linux, Some(Deb | Rpm | AppImage))
                | (DetectedOs::Windows, Some(Msi | SetupExe))
                | (DetectedOs::MacOS, Some(Dmg | Pkg))
        ) || kind.as_ref().is_some_and(AssetKind::is_portable);
        let arch = DetectedArch::parse_alias(&a.arch);
        let foreign_deb = matches!(kind, Some(Deb))
            && arch.is_some_and(|a| {
                self.foreign_deb_arches
                    .iter()
                    .any(|s| DetectedArch::parse_alias(s) == Some(a))
            });
        let app_package = os == DetectedOs::Windows && advertised_windows_app_package(a);
        let package_name = is_windows_app_package(std::path::Path::new(&a.name));
        let install = if !os.is_desktop() || (a.os != "all" && a.os != os.as_str()) {
            A::WrongPlatform
        } else if app_package && (!package_name || kind != Some(SetupExe)) {
            // Only a file that is itself an MSIX/AppX package can be handed to
            // the package deployer or the system App Installer.
            A::RequiresWindowsAppInstaller
        } else if !recognized {
            A::UnsupportedFormat
        } else if !foreign_deb
            && host.arch != DetectedArch::Universal
            && arch.is_some_and(|v| {
                v != host.arch && v != DetectedArch::Universal && !host.supports_guest(v)
            })
        {
            A::WrongArchitecture
        } else if (matches!(kind, Some(Deb)) && !self.deb_tools)
            || (matches!(kind, Some(Rpm)) && !self.rpm_tool)
        {
            A::MissingPackageTool
        } else if matches!(kind, Some(Deb | Rpm)) && !self.pkexec {
            A::MissingAuthorizationTool
        } else if app_package
            || arch.is_none()
            || host.arch == DetectedArch::Universal
            || matches!(kind, Some(Deb | Rpm))
        {
            // A registered desktop authorization agent cannot reliably be detected here.
            A::RequiresInspection
        } else {
            A::Available
        };
        // Format support alone supplies neither an update target nor removal consent.
        let update = if install.can_attempt() {
            A::RequiresInspection
        } else {
            install
        };
        let uninstall = if app_package {
            A::RequiresWindowsAppInstaller
        } else if matches!(kind, Some(Deb)) && os == DetectedOs::Linux {
            if !self.deb_tools {
                A::MissingPackageTool
            } else if !self.pkexec {
                A::MissingAuthorizationTool
            } else if !self.deb_removal_helper {
                A::MissingRemovalHelper
            } else {
                A::RequiresInspection
            }
        } else {
            A::RequiresInspection
        };
        ReleaseActions {
            observed_package_choice: None,
            default_selected: None,
            install,
            update,
            download: A::Available,
            uninstall,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn asset(kind: &str, os: &str, arch: &str) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: format!("sample.{kind}"),
            kind: kind.into(),
            os: os.into(),
            arch: arch.into(),
            download_url: "https://example.invalid/sample".into(),
            size_bytes: 1024,
            sha256: None,
            recommended: false,
            actions: None,
        }
    }
    #[test]
    fn windows_app_packages_install_through_the_system_without_inheriting_removal() {
        let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
        let mut item = asset("setup_exe", "windows", "x86_64");
        // With or without the in-process deployer, a package file is attempted:
        // the system App Installer is the fallback.
        for env in [
            InstallEnvironment::default(),
            InstallEnvironment {
                windows_app_deployment: true,
                ..Default::default()
            },
        ] {
            for name in ["Example.MSIX", "Example.msixbundle"] {
                item.name = name.into();
                item.download_url = "https://example.invalid/opaque".into();
                let action = env.actions(&item, host);
                assert_eq!(action.install, A::RequiresInspection);
                assert_eq!(action.update, A::RequiresInspection);
                assert_eq!(action.uninstall, A::RequiresWindowsAppInstaller);
                assert_eq!(action.download, A::Available);
            }
            // A package disguised behind another file name is never executed.
            item.name = "Example.exe".into();
            item.download_url = "https://example.invalid/Example%2eAPPXBUNDLE?download=1".into();
            let action = env.actions(&item, host);
            assert_eq!(action.install, A::RequiresWindowsAppInstaller);
            assert_eq!(action.download, A::Available);
        }
        item.name = "Example-x64.exe".into();
        item.download_url = "https://example.invalid/Example-x64.exe".into();
        assert!(InstallEnvironment::default()
            .actions(&item, host)
            .install
            .can_attempt());
    }

    #[test]
    fn tool_presence_architecture_and_removal_are_independent() {
        let host = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
        let (deb, rpm) = (
            asset("deb", "linux", "x86_64"),
            asset("rpm", "linux", "x86_64"),
        );
        for (dpkg, rpm_present) in [(false, false), (true, false), (false, true), (true, true)] {
            let tools = InstallEnvironment {
                deb_tools: dpkg,
                rpm_tool: rpm_present,
                pkexec: true,
                ..Default::default()
            };
            assert_eq!(tools.actions(&deb, host).install.can_attempt(), dpkg);
            assert_eq!(tools.actions(&rpm, host).install.can_attempt(), rpm_present);
            if dpkg {
                assert_eq!(tools.actions(&deb, host).uninstall, A::MissingRemovalHelper);
            }
        }
        let tools = InstallEnvironment {
            deb_tools: true,
            ..Default::default()
        };
        assert_eq!(
            tools.actions(&deb, host).install,
            A::MissingAuthorizationTool
        );
        let tools = InstallEnvironment {
            pkexec: true,
            ..tools
        };
        assert_eq!(
            tools.actions(&asset("deb", "linux", "arm64"), host).install,
            A::WrongArchitecture
        );
        assert_eq!(
            tools
                .actions(&asset("deb", "linux", "unknown"), host)
                .install,
            A::RequiresInspection
        );
        assert_eq!(
            tools
                .actions(&asset("deb", "linux", "arm64"), host)
                .download,
            A::Available
        );
        assert_eq!(
            tools
                .actions(&asset("setup_exe", "windows", "x86_64"), host)
                .install,
            A::WrongPlatform
        );
        let win = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
        let x86 = asset("setup_exe", "windows", "x86");
        assert_eq!(tools.actions(&x86, win).install, A::WrongArchitecture);
        assert!(tools
            .actions(&x86, win.with_confirmed_guest(DetectedArch::X86))
            .install
            .can_attempt());
        let arm = TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64);
        let intel = asset("dmg", "macos", "x86_64");
        assert_eq!(tools.actions(&intel, arm).install, A::WrongArchitecture);
        assert!(tools
            .actions(&intel, arm.with_confirmed_guest(DetectedArch::X86_64))
            .install
            .can_attempt());
        assert!(tools
            .actions(&asset("portable_tarball", "linux", "universal"), host)
            .install
            .can_attempt());
    }

    #[test]
    fn remote_action_claims_do_not_survive_deserialization() {
        let mut a = asset("deb", "linux", "arm64");
        a.actions = Some(ReleaseActions {
            observed_package_choice: None,
            default_selected: None,
            install: A::Available,
            update: A::Available,
            uninstall: A::Available,
            download: A::Available,
        });
        let json = serde_json::to_value(a).unwrap();
        assert_eq!(json["actions"]["install"], "available");
        assert!(serde_json::from_value::<ReleaseAsset>(json)
            .unwrap()
            .actions
            .is_none());
    }
}
