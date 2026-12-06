# Issue 02: Unified Cross-Platform Install/Update Planner & Asset Affinity (`installer/plan.rs`)

Status: ready-for-agent
Blocked by: 01

## Summary

Build the pure, cross-platform planning core (`src-tauri/src/installer/plan.rs`) that inspects an existing installation's layout, guards against external package managers and shared/protected directories, selects update assets with format affinity, and produces a deterministic `InstallPlan` for Windows, macOS, and Linux.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/plan.rs` (new file)
  - `src-tauri/src/installer/plan_tests.rs` (new file)
  - `src-tauri/src/installer/mod.rs` (export `pub mod plan;`)
  - `src-tauri/src/installer/paths.rs` (only add pure shared path-classification helpers if needed)
- Do not modify:
  - `src-tauri/src/commands/*` (belongs to Issue 05)
  - `src-tauri/src/installer/inplace.rs` (belongs to Issue 03)
  - `src-tauri/src/installer/platform/*` (belongs to Issue 04)
  - `src/*` (belongs to Issue 06)

## Implementation Details

### 1. Existing Installation Layout Detection (`InstalledLayout`)

Define pure, OS-injectable inspection structures (so Windows, macOS, and Linux layouts can all be tested on any host OS using simulated or temp-dir snapshots):

- `pub enum InstalledLayout`:
  - `None`
  - `NodeGlobal { pm: NodePm, package_name: String, pkg_dir: PathBuf }`
  - `ExternalPkgManager { manager: ExternalPmKind, package_hint: Option<String>, path: PathBuf }`
  - `SystemInstaller { kind_hint: Option<AssetKind>, install_path: PathBuf, has_uninstaller: bool }`
  - `YeziPortableDir { app_dir: PathBuf, entry_path: PathBuf, kind_hint: Option<AssetKind> }`
  - `ExternalSingleBinary { binary_path: PathBuf, parent_is_shared: bool }`
  - `ExternalDedicatedDir { app_dir: PathBuf, entry_path: PathBuf }`
  - `MacAppBundle { bundle_path: PathBuf, parent_dir: PathBuf, is_yezi_managed: bool }`
  - `LinuxAppImage { file_path: PathBuf, is_yezi_managed: bool }`

- Implement `detect_external_pm(path: &Path, resolved_symlink_target: Option<&Path>) -> Option<(ExternalPmKind, Option<String>)>`:
  - Windows Scoop: path contains `/scoop/apps/<pkg>/` (case-insensitive, normalized separators) -> `(Scoop, Some(pkg))`.
  - macOS / Linux Homebrew: path contains `/cellar/<pkg>/` or `/caskroom/<pkg>/` -> `(Homebrew, Some(pkg))`.
  - Nix: path starts with `/nix/store/` -> `(Nix, None)`.
  - Snap: path starts with `/snap/` -> `(Snap, pkg_segment)`.
  - Flatpak: path contains `/flatpak/app/<id>/` -> `(Flatpak, Some(id))`.
  - Provide `ExternalPmKind::suggested_upgrade_command(&self, pkg_hint: Option<&str>, fallback_name: &str) -> String` (e.g., `scoop update <pkg>`, `brew upgrade <pkg>`, `flatpak update <id>`, `snap refresh <pkg>`).

- Implement `is_shared_or_protected_dir(dir: &Path, host_os: DetectedOs, custom_scan_dirs: &[PathBuf], app_tokens: &[String]) -> bool`:
  - Always `true` for drive/filesystem roots, OS protected directories (reusing `scanner::scan_dirs` protected roots), `HOME`, `Desktop`, `Downloads`, `Program Files`, `Program Files (x86)`, `/Applications`, `~/Applications`, common bin dirs (`bin`, `sbin`, `shims`, `scripts`, `.local/bin`, `/usr/local/bin`), or any directory equal to a root entry in `custom_scan_dirs` when that dir holds multiple unrelated binaries/subdirs.
  - Also inspects real directory contents (when `dir.is_dir()`): if `dir` contains other unrelated executable files or multiple app subdirectories not matching `app_tokens`, mark `parent_is_shared = true`.

- Implement `inspect_existing_layout(existing: &InstalledApp, ctx: &LayoutProbeContext) -> InstalledLayout` following Spec §6.1 priority order:
  1. `NodePm`
  2. `ExternalPkgManager` (checking both raw path and symlink target)
  3. `MacAppBundle` (path is `*.app` or inside `*.app/Contents/...`)
  4. `LinuxAppImage` (file ends with `.appimage`)
  5. `SystemInstaller` (`msi`/`setup_exe`/`pkg`/`deb`/`rpm`, or `system_import` with valid `uninstall_command` or system package ownership)
  6. `YeziPortableDir` (contained in `owned_portable_dirs` or `install_scope == "yezi_portable"`)
  7. `ExternalSingleBinary` vs `ExternalDedicatedDir` (distinguishing shared parent dir like `D:\bin\jbgit.exe` vs dedicated folder like `D:\PortableApps\jbgit\jbgit.exe`).

- Implement `infer_legacy_scope(app: &InstalledApp, owned_portable_dirs: &[PathBuf]) -> InstallScope` for legacy rows where `install_scope.is_empty()`.

### 2. Asset Affinity Selection (`select_asset_for_plan`)

- Signature:
  ```rust
  pub fn select_asset_for_plan<'a>(
      assets: &'a [ReleaseAsset],
      repo: &str,
      host: TargetHost,
      mode: InstallMode,
      layout: &InstalledLayout,
      explicit_asset_name: Option<&str>,
  ) -> Result<&'a ReleaseAsset, PlanError>
  ```
- Rules:
  - When `explicit_asset_name` is `Some(name)`: find exact match in `assets` (or return `PlanError::AssetNotFound`).
  - When `mode == Install` or `matches!(layout, InstalledLayout::None)`: delegate to existing `release_assets::select_best_asset_for_repo_and_host(assets, repo, host)`.
  - When `mode == Update` (or `Auto` with active existing layout):
    - Filter `assets` to OS-compatible candidates, then apply the **Asset Affinity Matrix** (Spec §6.3):
      - `SystemInstaller` (Windows): allow `{msi, setup_exe}`, bonus for matching previous `kind_hint`.
      - `SystemInstaller` (macOS PKG): allow `{pkg, dmg}`, bonus for `pkg`.
      - `SystemInstaller` (Linux DEB): allow `{deb}` only.
      - `SystemInstaller` (Linux RPM): allow `{rpm}` only.
      - `ExternalSingleBinary`: allow `{portable_binary, portable_zip, portable_tarball}` (plus Windows non-installer `.exe` if `has_explicit_installer_keyword == false` — to be verified post-download by PE sniffer!), ranking `portable_binary` > `portable_zip` > `portable_tarball` for single-binary updates.
      - `ExternalDedicatedDir` / `YeziPortableDir`: allow `{portable_zip, portable_tarball, portable_binary}`, bonus for matching existing format.
      - `MacAppBundle`: allow `{dmg}` + `.app.zip` / `.app.tar.*` bundles, ranking `dmg` > `.app.zip` / `.app.tar.*`.
      - `LinuxAppImage`: allow `{appimage}` only.
    - **Fail-Closed**: if OS-compatible assets exist in the release, but NONE match the existing installation family, return `PlanError::IncompatibleUpdateFormat { current_family, available_kinds }` with a clear Chinese user message instructing the user to pick a new package format in App Detail if they wish to switch formats.

### 3. Post-Download `.exe` Disposition & Execution Plan (`build_install_plan`)

- Define `pub enum ExeDisposition { ExternalInstaller, StandaloneBinary }` and pure function:
  `resolve_exe_disposition(filename: &str, asset_kind: &AssetKind, inspection: &ExeInspection, mode: InstallMode, layout: &InstalledLayout) -> ExeDisposition` implementing Spec §6.2.
- Define `pub enum InstallStrategy`:
  - `NodePmUpgrade`
  - `BlockedByExternalPm { manager: ExternalPmKind, suggested_command: String }`
  - `ExternalInstaller { kind: AssetKind, existing_install_path: Option<PathBuf>, verify_static_version: bool }`
  - `InPlaceSingleBinary { target_file: PathBuf, scope: InstallScope }`
  - `InPlaceSingleBinaryFromArchive { target_file: PathBuf, archive_kind: AssetKind, scope: InstallScope }`
  - `OverlayExternalDedicatedDir { target_dir: PathBuf, existing_entry: PathBuf, archive_kind: AssetKind }`
  - `YeziPortableDir { app_dir: PathBuf, asset_kind: AssetKind, create_shortcut: bool, is_upgrade: bool }`
  - `MacAppBundleSwap { target_parent_dir: PathBuf, existing_bundle: Option<PathBuf>, source_kind: AssetKind, scope: InstallScope }`
  - `LinuxAppImagePlace { target_file: PathBuf, scope: InstallScope, is_upgrade: bool }`
- `build_install_plan(...) -> Result<InstallPlan, PlanError>` combines `mode`, `layout`, `asset`, `exe_disposition` (for Windows `.exe`), `custom_install_dir`, and `portable_dir` into a concrete `InstallPlan`.
  - Important detail: when updating an existing `YeziPortableDir` whose directory was originally created under an older `portable_dir` setting (before the user later changed `portable_dir`), keep updating in the **existing `app_dir`** rather than stranding the old copy!

## Acceptance Criteria

- [ ] Unit tests in `plan_tests.rs` cover the full cross-platform decision matrix (running on Windows, macOS, and Linux CI):
  - Windows `D:\bin\jbgit.exe` (shared dir) + bare `.exe` (CUI) -> `InPlaceSingleBinary` targeting `D:\bin\jbgit.exe`, `scope = ExternalInplace`, `create_shortcut = false`.
  - Windows `D:\bin\jbgit.exe` (shared dir) + `jbgit-win64.zip` -> `InPlaceSingleBinaryFromArchive` targeting `D:\bin\jbgit.exe`.
  - Windows `D:\PortableApps\MyApp\MyApp.exe` (dedicated dir) + `.zip` -> `OverlayExternalDedicatedDir` targeting `D:\PortableApps\MyApp`.
  - Windows `D:\PortableApps\MyApp\MyApp.exe` + bare `.exe` (CUI) -> `InPlaceSingleBinary` targeting `D:\PortableApps\MyApp\MyApp.exe`.
  - Windows `yezi-apps\owner-repo\app.exe` + `.zip` -> `YeziPortableDir` with `is_upgrade = true` (even if user changed `portable_dir` setting later).
  - Windows `SetupExe` with NSIS/Inno/WiX signature -> `ExternalInstaller` with `existing_install_path` preserved.
  - Windows Scoop (`C:\Users\u\scoop\apps\jbgit\current\jbgit.exe`) -> `BlockedByExternalPm(Scoop)` with `scoop update jbgit`.
  - macOS `~/Applications/Foo.app` + `.dmg` or `.app.zip` -> `MacAppBundleSwap` targeting `~/Applications` (not `/Applications`).
  - macOS `/opt/homebrew/Cellar/jbgit/1.0/bin/jbgit` (or symlink to Cellar) -> `BlockedByExternalPm(Homebrew)`.
  - Linux `~/Applications/Obsidian.AppImage` + `.AppImage` -> `LinuxAppImagePlace` targeting exact existing path `~/Applications/Obsidian.AppImage`.
  - Linux `~/.local/bin/jbgit` + bare binary or `.tar.gz` -> `InPlaceSingleBinary` / `InPlaceSingleBinaryFromArchive` targeting `~/.local/bin/jbgit`.
  - Linux `deb` update never jumps to `AppImage`; `rpm` update never jumps to `deb`.
  - Format mismatch (e.g., existing `ExternalSingleBinary` when Release only ships `.msi`) fails closed with `PlanError::IncompatibleUpdateFormat`.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly.
