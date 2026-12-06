# Issue 05: Unified `InstallEngine` Component Consolidation & Thin Command Wrappers (`installer/engine.rs`, `download.rs`, `uninstall.rs`)

Status: ready-for-agent
Blocked by: 02, 03, 04

## Summary

Consolidate ALL installation, update, download-for-install, and uninstall orchestration into ONE cohesive backend component (`src-tauri/src/installer/`), eliminating scattered business logic across `src-tauri/src/commands/installer_*.rs` and removing sideways command-to-command dependencies:

1. **Per-App Concurrency Lock (`InstallLockRegistry` in `installer/engine.rs` & `AppState`)**: Prevent concurrent install/update/uninstall races on the same canonical `app_id`.
2. **Download & Asset Gate Pipeline (`installer/download.rs`)**: Move `select_download_asset*`, `check_unverified_asset_gate`, `download_asset_with_fallback*`, `resolve_download_dir`, `DownloadAssetResult`, and `download_only` from `commands/installer_download.rs` and `commands/installer_install.rs` into `installer/download.rs`.
3. **Unified Uninstall Engine (`installer/uninstall.rs`)**: Consolidate `commands/installer_uninstall.rs` + `installer/executor_uninstall.rs` into `installer/uninstall.rs`, honoring `InstallScope` (`external_inplace` NEVER auto-deletes external user directories; `yezi_portable` safely cleans owned dir + shortcut; `macos_app` removes `.app` only when YeZi-installed; `node_pm` delegates to `node_pm::uninstall_managed`; `system_installer` runs official uninstaller).
4. **Unified Orchestrator (`installer/engine.rs`)**: Single entrypoint `InstallEngine::install_or_update(app_handle, state, InstallRequest)` wiring together:
   - `InstallLockRegistry` -> `plan::inspect_existing_layout` -> Node PM fast path / External PM guard -> `plan::select_asset_for_plan` (asset affinity!) -> `download::check_unverified_asset_gate` -> `download::download_asset_with_fallback` -> post-download PE `.exe` inspection (`pe_sniff`) -> `plan::build_install_plan` -> strategy execution (`inplace` / `portable` / `platform`) -> post-install path/version/uninstaller reconciliation -> `managed::record_installed`.
5. **Thin Command Layer & Clean Module Boundaries**:
   - Reduce `commands/installer_install.rs`, `commands/installer_download.rs`, and `commands/installer_uninstall.rs` to thin IPC parameter-validation & result-mapping wrappers (`install_app` accepts new optional `mode: Option<String>` with `#[tauri::command(rename_all = "camelCase")]`).
   - Update `commands/scanner.rs` to call `crate::installer::uninstall` / `crate::installer::paths` directly (no more `super::installer_uninstall::*`), and set `install_scope` explicitly during `import_matched_apps` (`node_pm`, `yezi_portable`, or `external_inplace` / `system_installer`).
   - Update `z_log.rs` module routing so all `installer::*` submodules (except `installer::downloader_*` / `installer::download` -> `"download"`) route to `"installer"`.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/mod.rs`
  - `src-tauri/src/installer/engine.rs` (new file)
  - `src-tauri/src/installer/download.rs` (new file)
  - `src-tauri/src/installer/uninstall.rs` (new file)
  - `src-tauri/src/installer/executor.rs` / `executor_uninstall.rs` (remove superseded glue once migrated cleanly)
  - `src-tauri/src/installer/managed.rs` (ensure `refresh_installed_apps` respects `install_scope`, e.g., `external_inplace` apps without static version remain editable)
  - `src-tauri/src/commands/installer_install.rs`
  - `src-tauri/src/commands/installer_download.rs`
  - `src-tauri/src/commands/installer_uninstall.rs`
  - `src-tauri/src/commands/scanner.rs`
  - `src-tauri/src/lib.rs` (wire `InstallLockRegistry` into `AppState`)
  - `src-tauri/src/z_log.rs`
- Do not modify:
  - `src/*` (belongs to Issue 06)
  - `CONTEXT.md` / `docs/adr/*` (belongs to Issue 07)

## Implementation Details

### 1. `InstallLockRegistry` (`installer/engine.rs`, `lib.rs`)

- Implement a lightweight mutex-guarded `HashSet<String>` keyed by canonical lowercase `app_id`, returning an RAII `InstallLockGuard<'a>` that removes the key on `Drop` (even on panic or early `?`).
- Add `pub install_locks: crate::installer::InstallLockRegistry` to `AppState` (and `AppState::test_with`).
- Acquire the lock at the start of both `engine::install_or_update` and `engine::uninstall`. If already held, immediately return `Err("该应用正在执行安装、更新或卸载操作，请稍后再试")`.

### 2. Unified `InstallEngine::install_or_update` Flow (`installer/engine.rs`)

Define:
```rust
pub struct InstallRequest {
    pub app_id: String,
    pub asset_name: Option<String>,
    pub custom_install_dir: Option<String>,
    pub allow_unverified: Option<bool>,
    pub mode: InstallMode,
}
```
Execution steps (with unified `WideEvent` tracing `install start` / `install done` / `install cancelled` / `install failed`):
1. Acquire per-app `InstallLockGuard`.
2. Load `existing: Option<InstalledApp>`, `portable_dir`, `custom_scan_dirs` from DB (short lock).
3. Inspect existing layout via `plan::inspect_existing_layout` (blocking thread for disk/symlink inspection).
4. Early strategy branches before any network call:
   - `InstalledLayout::NodeGlobal` (when `asset_name.is_none()` and `mode != Install`) -> run `node_pm::upgrade_managed`, write back `install_scope = "node_pm"`, return.
   - `InstalledLayout::ExternalPkgManager { manager, package_hint, .. }` (when `mode == Update` or `Auto` with `asset_name.is_none()` and `custom_install_dir.is_none()`) -> fail fast with actionable error containing `manager.suggested_upgrade_command(...)`.
5. Resolve `AppDetail` (revalidated past TTL when `asset_name.is_none()`) and pick asset via `plan::select_asset_for_plan(...)` (enforcing asset affinity and fail-closed on format mismatch!).
6. Enforce `download::check_unverified_asset_gate(&asset, req.allow_unverified)?`.
7. Download with mirror fallback + streaming SHA-256 verification via `download::download_asset_with_fallback(...)`.
8. Emit `yezi://download-progress` state `"installing"` with strategy-aware message (e.g., `"正在原地更新..."` / `"正在调起外部安装程序..."` / `"正在解压至便携目录..."`).
9. On Windows `.exe` downloads, run `pe_sniff::inspect_exe_file(&dest_path)` in `run_blocking` and compute `ExeDisposition`; build final `InstallPlan` via `plan::build_install_plan(...)`.
10. Before running `ExternalInstaller` during update, capture `before_static_version` (when `existing.version_source == Auto`).
11. Execute `InstallStrategy`:
    - `InPlaceSingleBinary` -> `inplace::atomic_swap_file`
    - `InPlaceSingleBinaryFromArchive` -> `inplace::extract_single_binary_for_inplace`
    - `OverlayExternalDedicatedDir` -> `inplace::overlay_external_dedicated_dir`
    - `YeziPortableDir` -> `portable::install_portable_*` (with manifest user-data preservation & `ShortcutPolicy`)
    - `MacAppBundleSwap` -> `platform::macos::install_dmg_into` / `install_app_archive_into`
    - `LinuxAppImagePlace` -> `platform::linux::install_appimage_into`
    - `ExternalInstaller` -> `platform::windows` / `macos` / `linux` + post-install path probe (`resolve_post_installer_path`) + `verify_external_installer_upgrade`
12. Build final `InstalledApp` with authoritative `install_path`, `install_method`, `install_scope`, `version`, `version_source` (reset to `Auto` on successful update), `asset_name`, `asset_sha256`, `uninstall_command`, and persist via `managed::record_installed`.

### 3. Unified `installer/uninstall.rs` & Scope-Safe Cleanup

- Move all helper functions & tests from `commands/installer_uninstall.rs` and `installer/executor_uninstall.rs` into `installer/uninstall.rs`.
- Enforce scope-aware cleanup:
  - Resolve effective scope via `InstallScope::from_db(&app.install_scope).unwrap_or_else(|| plan::infer_legacy_scope(&app, &owned_dirs))`.
  - `InstallScope::YeziPortable`: clean owned portable dir (still guarded by `is_owned_portable_dir` + `is_safe_owned_dir_for_removal`) + Windows desktop shortcut.
  - `InstallScope::NodePm`: run `node_pm::uninstall_managed`.
  - `InstallScope::ExternalInplace` / `InstallScope::SystemInstaller`: ONLY run official uninstaller if present; if none found, return clear error directing user to「从列表移除」— **NEVER delete external files or directories automatically**.
  - `InstallScope::MacosApp`: on macOS, remove `.app` bundle only if verified real `.app` directory inside `/Applications` or `~/Applications` (otherwise guide user to remove manually).

### 4. Thin IPC Command Wrappers (`commands/installer_*.rs`, `commands/scanner.rs`)

- `commands/installer_install.rs`:
  ```rust
  #[tauri::command(rename_all = "camelCase")]
  pub async fn install_app(
      app_handle: AppHandle,
      state: State<'_, AppState>,
      app_id: String,
      asset_name: Option<String>,
      custom_install_dir: Option<String>,
      allow_unverified: Option<bool>,
      mode: Option<String>,
  ) -> AppResult<InstalledApp>
  ```
  Normalizes `app_id`, parses `InstallMode::from_opt(mode.as_deref())`, delegates to `crate::installer::engine::install_or_update`.
- `commands/installer_download.rs` and `commands/installer_uninstall.rs`: pure thin wrappers delegating to `crate::installer::download` and `crate::installer::engine::uninstall`.
- `commands/scanner.rs`: replace `super::installer_uninstall::*` calls with `crate::installer::uninstall::*`; populate `install_scope` cleanly when importing (`node_pm`, `yezi_portable`, `system_installer` if uninstaller exists else `external_inplace`).
- `z_log.rs`: map `installer::download` to `"download"` and any other `installer::*` (e.g., `installer::engine`, `installer::plan`, `installer::inplace`, `installer::platform::*`, `installer::uninstall`, `installer::portable`) to `"installer"`.

## Acceptance Criteria

- [ ] All business logic previously in `commands/installer_install.rs`, `commands/installer_download.rs`, and `commands/installer_uninstall.rs` now resides under `src-tauri/src/installer/`; each command file contains only thin IPC wrappers (no direct filesystem mutation, registry querying, or download fallback orchestration).
- [ ] `commands/scanner.rs` has zero imports from `super::installer_uninstall`.
- [ ] Unit tests verify `InstallLockRegistry` blocks concurrent same-`app_id` operations, allows different `app_id`s concurrently, and releases cleanly on drop/error.
- [ ] Unit tests verify `uninstall` with `install_scope = "external_inplace"` (even when `install_method = "portable_binary"` or `"portable_zip"`) NEVER deletes external files/directories.
- [ ] All migrated unit tests from `installer_install`, `installer_download`, `installer_uninstall`, `executor_uninstall` pass in their new home under `src-tauri/src/installer/`.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly.
