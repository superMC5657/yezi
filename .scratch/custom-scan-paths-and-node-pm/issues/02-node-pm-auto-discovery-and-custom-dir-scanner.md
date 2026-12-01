# Issue 02: Zero-Subprocess Node Global Package Manager Discovery (`npm` / `pnpm` / `yarn` / `bun`) & `package.json` Parser

Status: ready-for-agent
Blocked by: 01

## Summary

Implement cross-platform, zero-subprocess auto-discovery of globally installed Node packages across `npm`, `pnpm`, `yarn`, and `bun` (including `nvm`, `fnm`, and `volta` environments), plus Layout 4 support for user-added custom Node global directories:

1. **Zero-Subprocess Global Root Discovery (`scanner/node_pm.rs`)**: Locate global `node_modules` directories using environment variables, `.npmrc` / pnpm rc config parsing, `PATH` binary prefix derivation, and standard OS paths across Windows, macOS, and Linux—without spawning `npm root -g` or any shell process.
2. **`package.json` & Shim Parser (`scanner/node_pm.rs`)**: Parse `<pkg>/package.json` and `@scope/<pkg>/package.json` (max 2 levels inside `node_modules`), extracting `name`, `version`, `author`, `repository`, `homepage`, and `bin` commands, resolving canonical `owner/repo` coordinates and verifying the installed shim/binary on disk.
3. **Layout 4 Integration (`scanner/custom_paths.rs`, `scanner/mod.rs`)**: Wire custom Node global directories into `scan_custom_dir` and unify all four discovery sources (`system` + `portable_dir` + `node_pm` + `custom_scan_dirs`) in `AppScanner::scan_all_sources`.

## Scope

- Allowed to modify:
  - `src-tauri/src/scanner/node_pm.rs` (new file)
  - `src-tauri/src/scanner/custom_paths.rs`
  - `src-tauri/src/scanner/mod.rs`
  - `src-tauri/src/scanner/tests.rs`
- Do not modify:
  - `src/*` (belongs to Issue 05)
  - `src-tauri/src/scanner/matcher.rs` (belongs to Issue 03)
  - `src-tauri/src/installer/*` (belongs to Issue 04)

## Implementation Details

### 1. Zero-Subprocess Global `node_modules` Discovery (`scanner/node_pm.rs`)

- Define internal candidate descriptor: `(PathBuf /* node_modules_dir */, Option<PathBuf> /* bin_dir */, SourceKind /* Npm | Pnpm | Yarn | Bun */)`.
- Collect and deduplicate roots (canonicalized / case-normalized on Windows) from:
  - **Environment variables**:
    - `npm_config_prefix` / `NPM_CONFIG_PREFIX` → `<prefix>/node_modules` (Windows) & `<prefix>/lib/node_modules` (Unix)
    - `NVM_SYMLINK` → `<dir>/node_modules`
    - `FNM_MULTISHELL_PATH` → `<dir>/node_modules` (Windows) / `<dir>/lib/node_modules` (Unix)
    - `VOLTA_HOME` → `<dir>/tools/image/packages/*/node_modules` (depth 1) or `tools/image/node/*/lib/node_modules`
    - `PNPM_HOME` → `<dir>/global/*/node_modules`
    - `YARN_GLOBAL_FOLDER` → `<dir>/node_modules`
    - `BUN_INSTALL` → `<dir>/install/global/node_modules`
  - **Config files (read-only, ignore `_authToken` / secret keys)**:
    - `~/.npmrc` (and `%APPDATA%\npm\etc\npmrc` / `$PREFIX/etc/npmrc`): parse `prefix=...` (strip surrounding quotes, skip comments `#`/`;`).
    - pnpm config (`%LOCALAPPDATA%\pnpm\config\rc`, `~/.config/pnpm/rc`, `~/Library/Preferences/pnpm/rc`, `$XDG_CONFIG_HOME/pnpm/rc`): parse `global-dir=...` or `pnpm-home=...`.
  - **`PATH` derivation**:
    - Inspect entries of `std::env::var_os("PATH")`; if an entry contains `npm` / `npm.cmd` / `node` / `pnpm` / `yarn` / `bun`, probe `<entry>/node_modules`, `<entry>/../lib/node_modules`, and `<entry>/global/*/node_modules` when those directories exist.
  - **Standard OS defaults**:
    - Windows: `%APPDATA%\npm\node_modules`, `%ProgramFiles%\nodejs\node_modules`, `%LOCALAPPDATA%\pnpm\global\*\node_modules`, `%LOCALAPPDATA%\Yarn\Data\global\node_modules`, `%USERPROFILE%\.bun\install\global\node_modules`.
    - macOS/Linux: `/usr/local/lib/node_modules`, `/opt/homebrew/lib/node_modules`, `~/.npm-global/lib/node_modules`, `~/.local/share/pnpm/global/*/node_modules`, `~/Library/pnpm/global/*/node_modules`, `~/.config/yarn/global/node_modules`, `~/.yarn/global/node_modules`, `~/.bun/install/global/node_modules`.
- Ensure **zero** `std::process::Command` calls during discovery.

### 2. `package.json` Parsing & Repository Coordinate Normalization (`scanner/node_pm.rs`)

- Enumerate packages inside each discovered `node_modules` root:
  - Read top-level `<pkg>/package.json`;
  - For `@scope` directories, read `<scope>/<pkg>/package.json`;
  - Ignore `.bin`, `.pnpm`, `.cache`, `npm`, `corepack`, and nested `node_modules`.
- Parse `package.json` fields via `serde_json::Value`:
  - `name` (`String`, required) and `version` (`String`, optional, default `""`);
  - `author` (`String` or `{ name }`) → `publisher`;
  - `bin`: either `String` (command name = unscoped package name) or `Object` (prefer key matching unscoped package name, else first key) → `cli_command`;
  - `repository` (`String` or `{ url }`) and `homepage` (`String`) → extract repository URL and normalize via helper `normalize_repo_coord(raw: &str) -> Option<String>` supporting:
    - `owner/repo` shorthand (`github:owner/repo`, `gitlab:owner/repo`, `owner/repo`)
    - `https://github.com/owner/repo(.git|#...)`
    - `git+https://github.com/owner/repo.git`
    - `git://github.com/owner/repo.git` / `ssh://git@github.com/owner/repo.git` / `git@github.com:owner/repo.git`
    - Return normalized `repository_url` (or `owner/repo` / `forge:owner/repo` compatible with `crate::forge::canonical_app_id`).
- Filter out non-CLI utility libraries that have neither `bin` nor `repository` coordinate (or keep packages with `bin` present; if `bin` is present, probe `<bin_dir>/<cmd>.cmd` / `<cmd>.ps1` / `<cmd>.exe` on Windows or `<bin_dir>/<cmd>` on Unix for `display_icon`).
- Emit `ScannedRawApp`:
  - `display_name`: unscoped package name (or `name`)
  - `display_version`: `version`
  - `publisher`: `author`
  - `install_location`: package root directory (parent of `package.json`)
  - `display_icon`: resolved shim/bin path if found on disk, else `package.json` path
  - `installed_at`: `AppScanner::detect_path_installed_at(&pkg_dir)`
  - `registry_key`: `Some(full_pkg_name)` (e.g. `@openai/codex` or `opencode-ai`)
  - `source_kind`: `Some(SourceKind::Npm | Pnpm | Yarn | Bun)`
  - `repository_url`: normalized URL/coord if present
  - `package_name`: `Some(full_pkg_name)`
  - `cli_command`: resolved primary `bin` name

### 3. Layout 4 & Unified Four-Source Orchestration (`scanner/custom_paths.rs`, `scanner/mod.rs`)

- In `scanner/custom_paths.rs`: when `scan_custom_dir` inspects a path that equals `node_modules` or directly contains `node_modules/`, classify PM kind from path hints (`pnpm`/`yarn`/`bun`, default `Npm`) and delegate to `node_pm::scan_node_modules_dir`.
- In `scanner/mod.rs`: add:
  ```rust
  pub fn scan_all_sources(
      portable_dir: Option<&Path>,
      custom_scan_dirs: &[PathBuf],
  ) -> Vec<ScannedRawApp>
  ```
  - Collect from:
    1. `Self::scan_system_apps()`
    2. `portable_dir` via `scan_portable_dir` (deduplicated against system apps via `CoveredPaths`)
    3. `node_pm::scan_global_node_packages()` (keep independent of `CoveredPaths` against `Registry`/`PortableDir` so desktop + npm dual installs both remain visible for Issue 03 multi-source switching; still deduplicate identical package root paths within Node PMs!)
    4. `custom_scan_dirs` via `scan_custom_dir` (deduplicated via `CoveredPaths` for non-Node entries; deduplicated by package path for custom Node global dirs)
  - Keep existing `scan_unmanaged(catalog, installed_ids)` delegating to `scan_unmanaged_with_sources(catalog, installed_ids, None, &[])` for full test compatibility.

## Acceptance Criteria

- [ ] Unit tests in `scanner/node_pm.rs` / `scanner/tests.rs` verify parsing `@openai/codex` (`repository: "https://github.com/openai/codex.git"`) and `opencode-ai` (`repository: "git+https://github.com/anomalyco/opencode.git"`, `bin: { "opencode": "./bin/opencode.js" }`) across simulated `npm`, `pnpm`, `yarn`, and `bun` directory trees.
- [ ] Unit tests verify `normalize_repo_coord` handles `owner/repo`, `github:owner/repo`, `git+https://...git`, `git@github.com:owner/repo.git`, and ignores invalid/non-repo URLs.
- [ ] Unit tests verify `.npmrc` `prefix=` parsing (with quotes, comments, and ignored `_authToken` lines) and `PATH` / `PNPM_HOME` / `BUN_INSTALL` / `NVM_SYMLINK` discovery using temp directories.
- [ ] Unit tests verify `scan_custom_dir` detects Layout 4 (`D:\nodejs\node_global` containing `node_modules` and direct `node_modules` paths) without descending into nested package `node_modules`.
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings` and `cargo test --manifest-path src-tauri/Cargo.toml` pass cleanly.
