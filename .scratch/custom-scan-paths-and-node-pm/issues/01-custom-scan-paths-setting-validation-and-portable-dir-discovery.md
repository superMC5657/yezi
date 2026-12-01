# Issue 01: Custom Scan Paths Setting Validation, Built-in `portable_dir` Discovery & Generic Custom Directory Scanner

Status: ready-for-agent
Blocked by: none

## Summary

Establish the foundational contracts, persistence/validation, and non-Node filesystem discovery layer for custom local scan paths and ZStore's built-in `portable_dir`:

1. **Settings & Backup Persistence (`commands/settings.rs`, `userdata/mod.rs`)**: Register `custom_scan_dirs` (JSON string array, default `"[]"`) in `MANAGED_SETTING_DEFS` and `IMPORT_SETTINGS_ALLOWLIST`, with validation rejecting drive roots, system directories, UNC paths, and control characters, deduplicating paths, and capping at 20 entries.
2. **Scanner Types Extension (`scanner/types.rs`)**: Add `SourceKind` variants (`PortableDir`, `CustomDir`, `Npm`, `Pnpm`, `Yarn`, `Bun`), `MatchReason` variants (`RepositoryCoord`, `PortableDirId`), optional `ScannedRawApp` fields (`repository_url`, `package_name`, `cli_command`), `MatchedSourceCandidate`, optional `AppMatchResult.alternative_sources`, and optional `ImportAppRequest` fields (`install_method`, `package_name`).
3. **Custom Path Management IPC (`commands/scanner.rs`, `commands/mod.rs`, `lib.rs`)**: Expose `list_custom_scan_dirs` and `save_custom_scan_dirs` commands returning `CustomScanDirEntry { path, exists }`.
4. **Built-in `portable_dir` & Custom Directory Scanner (`scanner/custom_paths.rs`, `scanner/mod.rs`)**:
   - Scan `portable_dir` (default `%LOCALAPPDATA%\Programs\z-store-apps` / platform portable root) as a built-in discovery source recognizing `<owner>-<repo>` subdirectories (`SourceKind::PortableDir`) without mixing it into `custom_scan_dirs`.
   - Scan user-configured `custom_scan_dirs` across Layout 1 (multi-app parent dir), Layout 2 (single app dir), and Layout 3 (bare CLI executable/shim dir) with depth limit `<= 2`, cache/hidden filtering, and a strict no-execution guardrail (never run `--version` on unknown binaries).

## Scope

- Allowed to modify:
  - `src-tauri/src/commands/settings.rs`
  - `src-tauri/src/commands/scanner.rs`
  - `src-tauri/src/commands/mod.rs`
  - `src-tauri/src/lib.rs`
  - `src-tauri/src/userdata/mod.rs`
  - `src-tauri/src/userdata/tests.rs`
  - `src-tauri/src/scanner/types.rs`
  - `src-tauri/src/scanner/custom_paths.rs` (new file)
  - `src-tauri/src/scanner/mod.rs`
  - `src-tauri/src/scanner/tests.rs`
- Do not modify:
  - `src/*` (belongs to Issue 05)
  - `src-tauri/src/scanner/matcher.rs` (belongs to Issue 03)
  - `src-tauri/src/installer/*` (belongs to Issue 04)

## Implementation Details

### 1. `custom_scan_dirs` Persistence & Validation (`commands/settings.rs`, `userdata/mod.rs`)

- Add `("custom_scan_dirs", SettingDefault::Static("[]"))` to `MANAGED_SETTING_DEFS` in `src-tauri/src/commands/settings.rs`.
- Add `"custom_scan_dirs"` to `IMPORT_SETTINGS_ALLOWLIST` in `src-tauri/src/userdata/mod.rs`.
- Add validation inside `validate_setting_value("custom_scan_dirs", value)` (and shared helper `validate_and_normalize_custom_scan_dirs(dirs: &[String]) -> Result<Vec<String>, String>`):
  - Reject control characters and non-JSON-array strings when written via `save_setting`;
  - Reject UNC paths (`\\server\share`, `//server/share`);
  - Expand environment variables via `crate::installer::paths::expand_env_path(raw)` for guardrail inspection while preserving normalized user string (trimmed, trailing separators stripped except keep valid syntax);
  - Reject filesystem/drive roots (`C:\`, `D:`, `/`) and protected OS directories (Windows: `%WINDIR%`, `C:\Windows` and descendants, `C:\ProgramData\Microsoft`; Unix: `/`, `/bin`, `/sbin`, `/usr`, `/etc`, `/var`, `/System`, `/Library`);
  - Deduplicate case-insensitively on Windows (exact on Unix);
  - Enforce maximum length of `20` directories.
- Normalize stored value on `save_setting("custom_scan_dirs", ...)` or validate strictly before writing so invalid backup imports cannot inject `/` or `C:\`.

### 2. Custom Scan Path IPC (`commands/scanner.rs`, `lib.rs`)

- Define `#[derive(Debug, Clone, Serialize, Deserialize)] pub struct CustomScanDirEntry { pub path: String, pub exists: bool }`.
- Implement `#[tauri::command] pub fn list_custom_scan_dirs(state: State<'_, AppState>) -> crate::AppResult<Vec<CustomScanDirEntry>>`:
  - Read `custom_scan_dirs` JSON array from DB (default empty), expand env vars to compute `exists = expanded.is_dir()`.
- Implement `#[tauri::command(rename_all = "camelCase")] pub fn save_custom_scan_dirs(state: State<'_, AppState>, dirs: Vec<String>) -> crate::AppResult<Vec<CustomScanDirEntry>>`:
  - Run `validate_and_normalize_custom_scan_dirs(&dirs)`, serialize to JSON, persist under key `"custom_scan_dirs"`, and return `Vec<CustomScanDirEntry>` with live `exists` flags.
- Register both commands in `src-tauri/src/lib.rs` `tauri::generate_handler![...]`.

### 3. Scanner Type Extensions (`scanner/types.rs`)

- Extend `SourceKind`:
  ```rust
  pub enum SourceKind {
      Registry,
      Scoop,
      Shortcut,
      Desktop,
      Appimage,
      MacosApp,
      PortableDir,
      CustomDir,
      Npm,
      Pnpm,
      Yarn,
      Bun,
  }
  ```
- Extend `MatchReason`:
  ```rust
  pub enum MatchReason {
      ExactName,
      PrefixName,
      Alias,
      Executable,
      BundleId,
      InstallDir,
      Publisher,
      Version,
      RepositoryCoord,
      PortableDirId,
  }
  ```
- Extend `ScannedRawApp` with backward-compatible optional fields (`#[serde(default, skip_serializing_if = "Option::is_none")]`):
  - `pub repository_url: Option<String>`
  - `pub package_name: Option<String>`
  - `pub cli_command: Option<String>`
- Add `MatchedSourceCandidate` and `AppMatchResult.alternative_sources: Vec<MatchedSourceCandidate>` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`).
- Extend `ImportAppRequest` with `#[serde(default)] pub install_method: Option<String>` and `#[serde(default)] pub package_name: Option<String>`.

### 4. `scanner/custom_paths.rs`: Built-in `portable_dir` & Custom Dir Layouts

- **`scan_portable_dir(base_dir: &Path) -> Vec<ScannedRawApp>`**:
  - Return empty if `!base_dir.is_dir()`.
  - Iterate direct child directories (depth 1). Skip hidden/`.`-prefixed or cache dirs.
  - Probe main binary inside each child dir via `AppScanner::find_exe_in_directory` (Windows) or executable probe on macOS/Linux (`.app` bundle / `.AppImage` / non-auxiliary executable binary).
  - Read PE version on Windows (`AppScanner::read_exe_version`), `Info.plist` on macOS, or `parse_appimage_stem` on Linux without ever running `--version`.
  - Set `registry_key = Some(dir_name)` (e.g. `owner-repo`), `source_kind = Some(SourceKind::PortableDir)`, `install_location = Some(dir_str)`.
- **`scan_custom_dir(dir: &Path) -> Vec<ScannedRawApp>`** (missing dir returns `Vec::new()` silently):
  - **Layout 4 handoff hook**: Leave a clean branch/hook when `dir` is `node_modules` or contains `node_modules/` so Issue 02 plugs in `scan_node_modules_dir` seamlessly.
  - **Layout 2 (Single app directory)**: Check if `dir` itself is a `.app` bundle (macOS), contains `package.json`, or yields a primary executable directly inside `dir` (via `find_exe_in_directory` / executable stem matching dir name).
  - **Layout 1 (Multi-app parent directory)**: Iterate depth-1 subdirectories (skipping `node_modules`, `.git`, cache/temp dirs) and extract each subdirectory containing a `.app`, `.AppImage`, `.desktop`, `package.json`, or valid primary executable.
  - **Layout 3 (Bare CLI executable directory)**: When `dir` contains multiple direct executables or CLI shims (Windows: `.exe`, `.cmd`, `.ps1` excluding auxiliary binaries; Unix: executable regular files/symlinks excluding `.so`/`.dylib`/`.txt`), emit one `ScannedRawApp` per entry with `cli_command = Some(stem)` and `source_kind = Some(SourceKind::CustomDir)`.
  - Enforce hard guardrail: **never execute scanned binaries** (`std::process::Command` must not be called on scanned executables).

## Acceptance Criteria

- [ ] `validate_and_normalize_custom_scan_dirs` unit tests verify: drive roots (`C:\`, `/`), system dirs (`C:\Windows`, `/usr`, `/System`), UNC paths (`\\host\share`), control chars, and `> 20` entries are rejected; valid paths are normalized and deduplicated.
- [ ] `list_custom_scan_dirs` and `save_custom_scan_dirs` round-trip via SQLite `settings` and report accurate `exists` flags for present vs missing folders.
- [ ] `userdata/tests.rs` verifies `custom_scan_dirs` survives export/import backup round-trip while invalid paths are rejected on import.
- [ ] `scan_portable_dir` unit tests with temp `<owner>-<repo>` directories detect the executable, set `SourceKind::PortableDir`, and keep `portable_dir` separate from `custom_scan_dirs`.
- [ ] `scan_custom_dir` unit tests with temp fixtures verify Layout 1 (multi-app parent), Layout 2 (single app), Layout 3 (bare CLI executables/shims), depth `<= 2`, and silent skipping of non-existent directories.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly.
