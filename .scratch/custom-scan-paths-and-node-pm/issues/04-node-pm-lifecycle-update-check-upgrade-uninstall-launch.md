# Issue 04: Node Package Manager Lifecycle (Registry Update Check, Argument-Array Upgrade/Uninstall, `package.json` Sync & Home-Dir Terminal Launch)

Status: ready-for-agent
Blocked by: 02, 03

## Summary

Implement the complete managed lifecycle in **My Apps** (`installed`) for applications imported via `npm`, `pnpm`, `yarn`, and `bun`, while enforcing strict security and non-destruction guardrails:

1. **Node PM Operations Module (`installer/node_pm.rs`)**:
   - Strict npm package name validator (`validate_npm_package_name`), public-only `.npmrc` `registry=` parser (never reading or forwarding `_authToken` / credentials), and unauthenticated npm registry `/latest` lookup via proxy-aware `reqwest` client (D5).
   - Argument-array process execution (`CREATE_NO_WINDOW` on Windows, timeout 120s, never `cmd /c <joined string>` or shell interpolation) for global upgrade (`install -g <pkg>@latest`, etc.) and uninstall (`uninstall -g <pkg>`, etc.), returning stderr tail + copyable CLI command on failure.
   - Local `package.json` version & `bin` command reader, plus OS terminal launcher starting the CLI command with working directory fixed to `user_home_dir()` (`%USERPROFILE%` / `$HOME`).
2. **Update Check & Tag Normalization (`commands/updates_check.rs`, `installer/managed.rs`)**:
   - Update `is_version_newer` to strip pure-alphabetic component tag prefixes (e.g. `rust-v0.167.0` → `0.167.0`, `cli-v1.2.3` → `1.2.3`) without breaking composite non-SemVer tags (`v26.02-v1.5.7-R2`).
   - Route Node PM apps in `check_for_updates` to query the npm registry first (falling back silently to GitHub Release on 401/403/network error), while best-effort fetching GitHub Release notes as changelog when an update exists.
3. **Install/Upgrade, Uninstall & Refresh Sync (`commands/installer_install.rs`, `commands/installer_uninstall.rs`, `installer/managed.rs`)**:
   - In `install_app`, when `asset_name.is_none()` and the existing DB row has `install_method` in `["npm", "pnpm", "yarn", "bun"]`, upgrade in place via `installer::node_pm` (skipping GitHub unverified-asset confirmation so both single update and "Update All" work smoothly).
   - In `uninstall_app`, dispatch Node PM rows to package-manager global uninstall; keep `system_import` (external custom scan dirs) strictly non-destructive (never `remove_dir_all` on external directories).
   - In `refresh_installed_apps`, re-read `<install_path>/package.json` for Node PM rows to auto-sync local versions updated outside ZStore and mark missing packages as ghost entries.
   - In `launch_installed_app`, launch Node PM / CLI shim entries inside the OS default terminal rooted at `user_home_dir()`.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/node_pm.rs` (new file)
  - `src-tauri/src/installer/mod.rs`
  - `src-tauri/src/installer/managed.rs`
  - `src-tauri/src/commands/updates_check.rs`
  - `src-tauri/src/commands/installer_install.rs`
  - `src-tauri/src/commands/installer_uninstall.rs`
  - `src-tauri/src/commands/tests.rs`
  - `src-tauri/src/installer/tests.rs`
- Do not modify:
  - `src/*` (belongs to Issue 05)
  - `src-tauri/src/scanner/*`

## Implementation Details

### 1. `installer/node_pm.rs`: Security, Registry, Upgrade, Uninstall & Terminal Launch

- **`is_node_pm_method(method: &str) -> bool`**: matches `"npm" | "pnpm" | "yarn" | "bun"`.
- **`validate_npm_package_name(pkg: &str) -> Result<&str, String>`**:
  - Trim check (no leading/trailing whitespace differences), length `1..=214`, no control chars/whitespace/shell metacharacters (`&|;<>^$()` `\"'`).
  - Optional `@scope/` where scope is `[a-z0-9][a-z0-9._-]*`; package name `[a-z0-9][a-z0-9._~-]*` (reject `.`, `..`, URLs, `git+`, path traversal).
- **`resolve_public_npm_registry() -> String`**:
  - Parse `~/.npmrc` (and `%APPDATA%\npm\etc\npmrc`) looking ONLY for `registry=...` lines.
  - Validate URL starts with `https://` or `http://`, strip trailing `/`, reject embedded `user:pass@`, and **explicitly ignore** `_authToken`, `_auth`, `//host/:_authToken`, `username`, `_password`. Default to `"https://registry.npmjs.org"`.
- **`fetch_latest_npm_version(pkg: &str) -> Result<String, String>`**:
  - Use unauthenticated proxy-aware `reqwest` client (via `crate::github::http` / `crate::forge::http` unauthenticated API/manifest client pattern respecting ADR-0025, zero GitHub token).
  - Request `<registry>/<url_encoded_pkg>/latest` (e.g. `@openai%2Fcodex/latest` or `/<pkg>/latest` supported by standard npm & npmmirror registries), parse JSON `version` field.
- **`upgrade_package` / `uninstall_package`**:
  - Resolve binary path for `npm`/`pnpm`/`yarn`/`bun` (`which` / `PATH` search preferring `.cmd`/`.exe` on Windows).
  - Execute with `std::process::Command::new(&bin).args([...])` (`CREATE_NO_WINDOW = 0x08000000` on Windows) with bounded wait/timeout (120s).
  - Commands:
    - Upgrade: `npm install -g <pkg>@latest`, `pnpm add -g <pkg>@latest`, `yarn global add <pkg>@latest`, `bun add -g <pkg>@latest`.
    - Uninstall: `npm uninstall -g <pkg>`, `pnpm remove -g <pkg>`, `yarn global remove <pkg>`, `bun remove -g <pkg>`.
  - On non-zero exit or missing binary, return actionable error including the copyable manual command (e.g. `执行失败，可手动运行: npm install -g @openai/codex@latest\n<stderr_tail>`).
- **`read_package_meta(pkg_dir: &Path) -> Option<InstalledNodePkgMeta>`**:
  - Reads `<pkg_dir>/package.json` for `name`, `version`, and primary `bin` command name (validated as safe filename/command without path separators or shell chars).
- **`launch_cli_in_terminal(cli_cmd: &str, pkg_dir: &Path) -> Result<(), String>`**:
  - Working dir = `crate::installer::paths::user_home_dir().unwrap_or_else(std::env::temp_dir)`.
  - Validate `cli_cmd` (non-empty, alphanumeric + `-_.`).
  - Windows: check if `wt.exe` exists on `PATH`; if yes spawn `wt.exe -d <home> cmd /k <cli_cmd>`; else spawn `cmd.exe /c start "" /D <home> cmd /k <cli_cmd>` (or `pwsh` fallback).
  - macOS: spawn `osascript -e` launching `Terminal` with `do script "cd <posix_quoted_home> && <cli_cmd>"`.
  - Linux: probe `x-terminal-emulator`, `gnome-terminal`, `konsole`, `xfce4-terminal`, `alacritty`, `kitty`, `wezterm`, `xterm` with working dir `<home>` executing `<cli_cmd>`.

### 2. Tag Prefix Normalization & Update Check (`installer/managed.rs`, `commands/updates_check.rs`)

- In `installer/managed.rs::is_version_newer`:
  - Before SemVer parsing, strip component prefixes matching `^[A-Za-z][A-Za-z0-9_-]*-v(?=\d)` (such as `rust-v0.167.0` → `0.167.0`) **only** when the prefix does not look like a leading version segment (`v26.02-v1.5.7-R2` has digits before `-v` and must remain untouched).
- In `commands/updates_check.rs`:
  - In `latest_version_for_app(state, app, force_refresh)`:
    - If `is_node_pm_method(&app.install_method)` and `validate_npm_package_name(&app.asset_name).is_ok()`:
      1. Try `fetch_latest_npm_version(&app.asset_name).await`.
      2. If `Ok(npm_ver)`: compute `has_update = should_include_update(&app.version, &npm_ver, rule.as_ref())`; if `has_update` (or if changelog needed), best-effort call `latest_release(state, &app.app_id, force_refresh).await` for `body` (fallback `""` on error).
      3. On `Err(_)` (401/403/timeout/offline): fall back to `latest_release(state, &app.app_id, force_refresh).await`.

### 3. `install_app`, `uninstall_app`, `refresh_installed_apps` & `launch_installed_app`

- **`commands/installer_install.rs`**:
  - Right after `require_app_id(&app_id)`, check DB for existing `InstalledApp` with `is_node_pm_method(&existing.install_method)` when `asset_name.is_none()`.
  - If matched: invoke `node_pm::upgrade_package(&existing.install_method, &existing.asset_name)` inside `run_blocking`, re-read `<existing.install_path>/package.json` for updated `version` (fallback to latest npm version if unchanged/unreadable), call `record_installed`, and return the updated `InstalledApp` directly (bypassing `check_unverified_asset_gate` and GitHub asset download).
- **`commands/installer_uninstall.rs`**:
  - Add branch for `is_node_pm_method(&app.install_method)`: run `node_pm::uninstall_package(&app.install_method, &app.asset_name)`, then `remove_managed`. Do **not** touch `owned_portable_dirs` or desktop shortcuts for Node PM rows unless inside ZStore's own portable dir.
  - Keep `system_import` branch strictly unchanged: never call `remove_dir_all` on external custom directories!
- **`installer/managed.rs`**:
  - `refresh_installed_apps`: for `is_node_pm_method(&app.install_method)`, check `<app.install_path>/package.json`; if missing, push to `ghost_app_ids`; if `version` differs from `app.version`, update `app.version` and push to `corrected_versions`.
  - `launch_installed_app`: if `installed_app_opt` has `is_node_pm_method(&app.install_method)` (or `target_path` ends with `.cmd`/`.ps1`), extract `cli_command` from `package.json` (or shim filename stem) and call `node_pm::launch_cli_in_terminal` with `user_home_dir()`.

## Acceptance Criteria

- [ ] `validate_npm_package_name` unit tests accept `@openai/codex`, `opencode-ai`, `foo.bar` and reject `; rm -rf`, `../evil`, `git+https://...`, whitespace, and empty strings.
- [ ] `parse_public_npm_registry_from_npmrc` unit tests confirm `registry=https://registry.npmmirror.com/` is parsed while `_authToken=...` and `//registry.npmjs.org/:_authToken=...` are completely ignored.
- [ ] `is_version_newer` unit tests verify `is_version_newer("0.166.0", "rust-v0.167.0") == true`, `is_version_newer("0.167.0", "rust-v0.167.0") == false`, and `is_version_newer("1.0.0", "v26.02-v1.5.7-R2") == false`.
- [ ] `refresh_installed_apps` unit test verifies a Node PM `InstalledApp` automatically updates its version when `<install_path>/package.json` changes on disk, and becomes a ghost entry when `package.json` is deleted.
- [ ] `uninstall_app` tests confirm external custom dir `system_import` entries without an official uninstaller return an error without deleting any file/folder in the custom directory.
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings` and `cargo test --manifest-path src-tauri/Cargo.toml` pass cleanly.
