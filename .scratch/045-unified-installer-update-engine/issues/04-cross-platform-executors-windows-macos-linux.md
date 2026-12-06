# Issue 04: Cross-Platform Execution Adapters — Windows, macOS & Linux (`installer/platform/`)

Status: ready-for-agent
Blocked by: 01, 02, 03

## Summary

Consolidate and upgrade OS-specific execution adapters into `src-tauri/src/installer/platform/` (`mod.rs`, `windows.rs`, `macos.rs`, `linux.rs`), fixing all cross-platform install/update gaps identified in the spec:

1. **Windows (`platform/windows.rs`)**:
   - MSI (silent `/qn /norestart` + `MSIFASTINSTALL=7` -> GUI fallback), Setup EXE (interactive wizard), and **MSIX/MSIXBundle** handoff via `ShellExecuteExW("open")` (instead of broken `Command::new`).
   - Shortcut policy: never create shortcuts for CLI/single-file binaries or external in-place updates; on YeZi portable upgrade, refresh shortcut only if it already exists.
2. **macOS (`platform/macos.rs`)**:
   - Target-aware `.app` bundle installation & in-place atomic swap for BOTH **DMG** and **`.app.zip` / `.app.tar.*`**:
     - Update existing `MacAppBundle`: swap in-place in its **existing parent directory** (e.g. `~/Applications`, `/Applications`, or custom folder).
     - Fresh install: check `/Applications` writability and automatically fall back to `~/Applications` (aligning implementation with ADR-0004).
   - PKG (`open -W`) + `Info.plist` version probe after install/update.
3. **Linux (`platform/linux.rs`)**:
   - **AppImage**: Replace the broken `~/Downloads` blocking launcher with proper **managed install** (copy to `portable_dir/<owner>-<repo>/<clean>.AppImage`, `chmod 0o755`, non-blocking) and **in-place atomic update** (replace exact existing `.AppImage` file via `inplace::atomic_swap_file`, keeping `.desktop` Exec & dock links intact).
   - **RPM**: Fix `rpm_install_argv` from `pkexec rpm -i` to **`pkexec rpm -U`** so upgrading an already-installed RPM succeeds.
   - **DEB**: Maintain `pkexec dpkg -i`, plus `dpkg-query` / `rpm -q` static version probing after external package install.
4. **Post-External-Installer Verification (`platform/mod.rs`)**:
   - Preserve existing valid `install_path` if post-install sniffing returns empty.
   - Verify static version on external installer updates: when `existing` had an authoritative static version (`VersionSource::Auto`) confirmed before running the installer, and after exit code 0 the on-disk static version is still identical to `existing.version` (and strictly older than target release), surface a clear "installer exited without upgrading (possibly cancelled)" error instead of writing a false version to SQLite.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/platform/mod.rs` (new file)
  - `src-tauri/src/installer/platform/windows.rs` (new file, migrating `executor_windows.rs`)
  - `src-tauri/src/installer/platform/macos.rs` (new file, migrating `executor_macos.rs`)
  - `src-tauri/src/installer/platform/linux.rs` (new file, migrating `executor_linux.rs`)
  - `src-tauri/src/installer/executor.rs` (re-export `platform::*` during transition so existing tests stay green until Issue 05 finishes consolidation)
  - `src-tauri/src/installer/executor_windows.rs`, `executor_macos.rs`, `executor_linux.rs` (thin re-exports or removed once `executor.rs` delegates cleanly)
  - `src-tauri/src/installer/tests.rs` (update `rpm_install_argv` expectation from `-i` to `-U` and add new cross-platform unit tests)
- Do not modify:
  - `src-tauri/src/commands/*` (belongs to Issue 05)
  - `src/*` (belongs to Issue 06)

## Implementation Details

### 1. Windows Adapter (`installer/platform/windows.rs`)

- Migrate `install_msi`, `install_setup_exe`, and `install_fallback_default`.
- Add `install_msix(installer_path: &Path) -> Result<InstallOutcome, String>`:
  - Validate `.msix` / `.msixbundle` extension and file existence.
  - Reuse `ShellExecuteExW("open")` (extract shared helper or place in `platform/windows.rs` so both MSIX and `.lnk` uninstaller can share the RAII `OwnedProcessHandle` safely without duplicating unsafe Win32 code!).
- Update desktop shortcut helpers (`ShortcutPolicy`):
  - `CreateIfMissing`: create shortcut (used for fresh YeZi GUI portable ZIP/tarball).
  - `RefreshExistingOnly`: only overwrite desktop `.lnk` if `find_desktop_shortcut` already exists (used when upgrading a YeZi GUI portable app so user-deleted shortcuts stay deleted).
  - `Never`: do not touch Desktop (used for `PortableBinary`, `ExternalSingleBinary`, `ExternalDedicatedDir`).

### 2. macOS Adapter (`installer/platform/macos.rs`)

- Add `choose_fresh_macos_apps_dir(sys_apps: &Path, user_apps: &Path) -> PathBuf` (pure/injectable helper):
  - Probe `sys_apps` (`/Applications`) writability via `inplace::preflight_parent_writable`; if writable use `sys_apps`, otherwise create and use `user_apps` (`~/Applications`).
- Upgrade `install_dmg_into(installer_path: &Path, target_parent_dir: Option<&Path>, existing_bundle: Option<&Path>) -> Result<InstalledBundleResult, String>`:
  - Keep `DmgMountGuard` RAII detach and symlink-rejecting `find_app_bundle`.
  - Determine destination parent dir: `target_parent_dir` (from `MacAppBundleSwap`) -> else `choose_fresh_macos_apps_dir("/Applications", "~/Applications")`.
  - If `existing_bundle` exists in `dest_parent` and its name differs slightly from DMG's `.app` name (or matches), atomically swap while cleaning up old bundle safely (never leaving two duplicate `.app` bundles side-by-side when updating!).
  - Return `InstalledBundleResult { bundle_path, detected_version: Option<String> }` (reading `Contents/Info.plist` via `scanner::macos::parse_info_plist_xml`).
- Add `install_app_archive_into(archive_path: &Path, archive_kind: &AssetKind, target_parent_dir: &Path, existing_bundle: Option<&Path>) -> Result<InstalledBundleResult, String>`:
  - Unpack `.app.zip` / `.app.tar.*` into temp staging dir, find the real `.app` bundle (rejecting symlinks), and run `stage_and_swap_app_bundle` into `target_parent_dir`!

### 3. Linux Adapter (`installer/platform/linux.rs`)

- Fix `rpm_install_argv(path: &Path) -> Vec<String>`:
  - Change `"-i"` to `"-U"` (`["pkexec", "rpm", "-U", path]`).
- Replace `install_appimage`:
  - `pub fn install_appimage_into(downloaded_path: &Path, target_file: &Path, is_upgrade: bool) -> Result<InstallOutcome, String>`:
    - On update (`is_upgrade == true`): call `crate::installer::inplace::atomic_swap_file(downloaded_path, target_file)` (preserves exact existing path & filename and sets `0o755`).
    - On fresh install (`is_upgrade == false`): ensure parent dir exists (e.g., `portable_dir/<owner>-<repo>/`), copy via sibling staging file -> `chmod 0o755` -> atomic rename to `target_file`.
    - **Never spawn/execute the AppImage during install/update**!
- Keep `deb_install_argv` (`pkexec dpkg -i`), `dpkg_list_argv`, `rpm_list_argv`, `resolve_deb_installed_path`, `resolve_rpm_installed_path`.
- Add pure argv helpers for post-install static version check: `dpkg_query_version_argv(pkg)` and `rpm_query_version_argv(pkg)`.

### 4. External Installer Post-Verification (`installer/platform/mod.rs`)

- Define pure helper `verify_external_installer_upgrade(before_static_ver: Option<&str>, after_static_ver: Option<&str>, target_release_ver: &str) -> Result<(), String>`:
  - If `before` is `Some(b)` and `after` is `Some(a)` (both non-empty), and `scanner::version::same_version(b, a)` AND `managed::is_version_newer(a, target_release_ver)`:
    - Return `Err("外部安装程序已退出，但系统检测到的本地版本仍停留在 <after>（未升级至 <target>），可能已被取消或未完成升级")`.
  - Otherwise `Ok(())` (so apps without readable static version or installers that successfully bumped version always pass).
- Define pure helper `resolve_post_installer_path(probed: Option<String>, existing: Option<&Path>) -> String`:
  - Prefer `probed` when non-empty; otherwise fall back to `existing` if it still exists on disk (never wiping a valid `install_path` to `""`).

## Acceptance Criteria

- [ ] Unit tests verify:
  - `rpm_install_argv` produces `["pkexec", "rpm", "-U", ...]`.
  - `install_appimage_into` copies to managed dir on fresh install with `0o755` (Unix) without spawning the binary, and atomically replaces the exact existing filename on update.
  - `choose_fresh_macos_apps_dir` falls back to `user_apps` when `sys_apps` is unwritable (tested with read-only / non-existent temp dirs).
  - `install_app_archive_into` unpacks a `.app.zip` and atomically swaps an existing `.app` bundle in a custom parent dir (`~/Applications` fixture) while preserving v1 on simulated failure.
  - `verify_external_installer_upgrade` rejects unchanged static version when target is newer, accepts upgraded version, and accepts missing static version.
  - `resolve_post_installer_path` preserves existing path when probing returns `None`.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly on Windows (and all cross-platform pure helpers compile cleanly with `#[cfg(any(..., test))]`).
