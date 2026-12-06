# Issue 03: Cross-Platform Atomic In-Place Placement, Safe Overlay & Portable Manifest (`installer/inplace.rs`, `installer/portable.rs`)

Status: ready-for-agent
Blocked by: 01, 02

## Summary

Implement the safe, atomic, cross-platform file & directory placement primitives that execute in-place updates and managed portable installs without risking sibling files, user configs/data, or partial upgrades:

1. **Preflight Safety & Symlink Guards (`installer/inplace.rs`)**: Reject UNC/network paths, protected/system roots, unwritable target directories, and symlinks pointing into external package-manager or protected stores before mutating disk.
2. **Atomic Single-File Replacement (`atomic_swap_file`)**: Replace a standalone binary or AppImage in-place while preserving exact filename and Unix executable permissions, with Windows lock retry (`ERROR_SHARING_VIOLATION` / `ERROR_ACCESS_DENIED`), `.bak` rollback, and clear running-process error messaging.
3. **Single-Binary Extraction from Archives (`extract_single_binary_for_inplace`)**: Unpack a ZIP/Tarball to a temp staging dir, verify it is a single-binary archive (not a multi-DLL runtime bundle), locate the matching primary binary, and atomically swap ONLY the target file in a shared CLI directory (e.g. `D:\bin\jbgit.exe`).
4. **ZIP & Tarball Parity + YeZi Portable Manifest (`installer/portable.rs`, `.yezi-manifest.json`)**:
   - Unify single top-level wrapper directory stripping across BOTH ZIP and Tarball (preserving multi-root layouts like `bin/` + `lib/`).
   - Write `.yezi-manifest.json` inside YeZi-owned portable dirs; on upgrade, preserve untracked user files/dirs (configs, databases, profiles) across atomic directory swap (with a safe fallback heuristic for legacy manifest-less YeZi installs).
5. **External Dedicated Directory Safe Overlay (`overlay_external_dedicated_dir`)**: Update an external single-app folder (e.g., `D:\PortableApps\MyApp\`) via staged extraction + per-file `.bak` backup ledger + full rollback on error, **never deleting unknown user files/dirs**.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/inplace.rs` (new file)
  - `src-tauri/src/installer/inplace_tests.rs` (new file)
  - `src-tauri/src/installer/portable.rs` (or refactor `executor_portable.rs` into `portable.rs` while keeping re-export compatibility until Issue 05 cleans up)
  - `src-tauri/src/installer/executor_portable.rs`
  - `src-tauri/src/installer/executor_portable_tests.rs`
  - `src-tauri/src/installer/mod.rs` (export `pub mod inplace;`)
- Do not modify:
  - `src-tauri/src/commands/*` (belongs to Issue 05)
  - `src-tauri/src/installer/executor_windows.rs`, `executor_macos.rs`, `executor_linux.rs` (belongs to Issue 04)
  - `src/*` (belongs to Issue 06)

## Implementation Details

### 1. Preflight Guards & Symlink Handling (`installer/inplace.rs`)

- `preflight_parent_writable(parent_dir: &Path) -> Result<(), String>`:
  - Reject UNC/network paths (`paths::is_windows_network_path`).
  - Create and remove a unique probe file `.yezi-write-probe-<pid>-<nonce>` in `parent_dir`; on failure return an actionable Chinese error mentioning insufficient permissions and the directory path.
- `resolve_safe_file_target(target_file: &Path) -> Result<PathBuf, String>`:
  - Inspect `symlink_metadata(target_file)`.
  - If `target_file` is a symlink: resolve via `canonicalize`, check `plan::detect_external_pm` and protected system dirs; if pointing into a PM store or protected dir, reject with error; if pointing to a regular writable user file, return the resolved target path so the symlink itself stays intact while the real target binary is atomically updated.
  - Otherwise return `target_file.to_path_buf()`.

### 2. Single-File Atomic Replacement (`atomic_swap_file`)

- `pub fn atomic_swap_file(new_binary_src: &Path, target_file: &Path) -> Result<PathBuf, String>`:
  - Resolve safe target via `resolve_safe_file_target(target_file)`.
  - Verify parent dir exists and passes `preflight_parent_writable`.
  - Stage new file in same parent dir (`sibling_temp_file(target, "stage")`) wrapped in an RAII `TempFileGuard`: copy bytes from `new_binary_src`, `sync_all()`.
  - On Unix: preserve existing file's permissions if target exists (ensuring at least `0o755` user/group/other exec bits), otherwise set `0o755`.
  - **Windows swap**:
    1. Rename `target -> bak` using bounded retry (5 × 50ms on `PermissionDenied` / raw OS errors `5`, `32`). On failure, map lock errors to `"无法替换目标文件（可能应用正在运行或文件被占用）(<path>)，请关闭应用后重试"`.
    2. Rename `stage -> target`. If this fails, immediately rename `bak -> target` to restore v1 and return an error stating rollback succeeded (or where `.bak` remains if restore also failed).
    3. Disarm stage guard and remove `bak`.
  - **Unix swap**:
    - `std::fs::rename(stage, target)` (atomic on POSIX even if `target` is currently executing). Disarm guard on success.
  - Return final `target` path.

### 3. Single-Binary Extraction from Archive (`extract_single_binary_for_inplace`)

- `pub fn extract_single_binary_for_inplace(archive_path: &Path, archive_kind: &AssetKind, target_file: &Path, app_hints: &[&str]) -> Result<PathBuf, String>`:
  - Unpack archive into a temporary staging directory (using `portable`'s safe ZipSlip-protected, quota-capped unpacker, stripping single top-level wrapper dir).
  - Inspect extracted files:
    - Reject if archive contains runtime shared libraries / multi-file app resources (e.g., `*.dll`, `*.so`, `*.dylib`, `*.pak`, `*.asar`, `resources/`, `locales/`), returning a clear error: `"最新归档包含多个运行依赖文件，无法直接覆盖共享目录中的单文件程序；请在应用详情页选择单文件资产或独立目录安装"`.
    - Locate the matching binary inside staging (priority: exact filename match with `target_file.file_name()` -> exact stem match after `clean_portable_binary_name` -> match against `app_hints` -> sole executable file in archive).
    - If none found, fail with clear error.
  - Call `atomic_swap_file(&matched_bin, target_file)` and clean up staging dir via RAII guard.

### 4. YeZi Portable Dir Manifest & ZIP Top-Level Strip (`installer/portable.rs` / `executor_portable.rs`)

- Unify single-top-level directory stripping for **both** ZIP and Tarball:
  - In `install_portable_zip_into`, after `unpack_zip_entries` into `staging_dir`, use `single_top_level_dir(staging_dir)` (skipping `.app` bundles on macOS so `Foo.app` is NOT stripped into `Contents/`!).
- Define `.yezi-manifest.json` (`const YEZI_MANIFEST_FILE: &str = ".yezi-manifest.json"`):
  ```rust
  #[derive(Serialize, Deserialize)]
  struct PortableManifest {
      schema: u32,           // 1
      files: Vec<String>,    // normalized forward-slash relative paths
  }
  ```
- During `commit_portable_staging` when `app_dir.exists()`:
  - **Preserve user data before `atomic_swap_dir`**:
    - Read `app_dir/.yezi-manifest.json` if present -> `tracked: HashSet<String>`.
    - If manifest exists: copy every file/subdir in `app_dir` whose relative path is NOT in `tracked` (excluding `.yezi-manifest.json` and `.yezi-*` temp artifacts) into `promote_dir` if `promote_dir` does not already contain that relative path.
    - If manifest does NOT exist (legacy YeZi install upgrading for the first time): preserve non-colliding user-data entries (`config/`, `data/`, `profiles/`, `userdata/`, `plugins/`, and non-colliding `.json`/`.yaml`/`.yml`/`.toml`/`.ini`/`.conf`/`.db`/`.sqlite`/`.env`/`.txt` config files excluding `LICENSE*`/`README*`).
  - Write new `promote_dir/.yezi-manifest.json` listing all freshly extracted files before atomic swap.
- Allow callers to control desktop shortcut behavior (`ShortcutPolicy::CreateIfMissing`, `ShortcutPolicy::RefreshExistingOnly`, `ShortcutPolicy::Never`) so CLI binaries and external in-place updates never create unwanted desktop shortcuts.

### 5. External Dedicated Directory Safe Overlay (`overlay_external_dedicated_dir`)

- `pub fn overlay_external_dedicated_dir(archive_path: &Path, archive_kind: &AssetKind, target_dir: &Path) -> Result<PathBuf, String>`:
  - Guardrails: verify `target_dir` is an existing real directory (not a symlink), passes `preflight_parent_writable`, and is NOT a protected/shared directory.
  - Extract archive into sibling temp staging dir (with single top-level dir stripped, preserving `.app` if applicable).
  - Create sibling backup dir `.yezi-bak-<pid>-<nonce>` (RAII-tracked).
  - Maintain `OverlayLedger { backed_up: Vec<(PathBuf, PathBuf)>, created_files: Vec<PathBuf>, created_dirs: Vec<PathBuf> }`.
  - For each file in `promote_dir`:
    - If destination exists: move destination file to backup mirror path inside `.yezi-bak` (with Windows lock retry); record in `backed_up`.
    - Move staged file into destination; record in `created_files` if new.
  - On ANY failure: rollback in reverse order (remove newly created files/empty dirs, move all backed-up files back to original paths), clean temp dirs, and return clear error (highlighting locked file if applicable).
  - On success: remove `.yezi-bak` and staging dir; **never delete any file in `target_dir` that wasn't part of the archive** (user configs, plugins, databases stay 100% intact).

## Acceptance Criteria

- [ ] Unit tests in `inplace_tests.rs` verify:
  - `atomic_swap_file` updates `D:\bin\jbgit.exe` (temp shared dir) in-place, preserves exact filename `jbgit.exe` and all sibling binaries, rolls back cleanly when rename fails midway, and sets `0o755` on Unix.
  - `extract_single_binary_for_inplace` extracts `jbgit.exe` from a ZIP/tar.gz containing `jbgit-v2/jbgit.exe` + `README.md` + `LICENSE` and replaces ONLY `jbgit.exe` without dropping `README.md` into the shared dir; rejects a multi-DLL bundle archive with a clear error.
  - `overlay_external_dedicated_dir` replaces `app.exe` and `core.dll`, adds new `extra.dll`, preserves untouched `config.yaml` and `data/user.db`, and rolls back completely if a later file fails to replace (simulated error injection).
  - Symlink pointing to a Homebrew/Scoop/protected path is rejected before any disk mutation; symlink pointing to a user-owned regular file updates the target without clobbering the symlink.
  - YeZi portable upgrade preserves untracked `config.yaml` and `data/state.db` via `.yezi-manifest.json`, while removing obsolete v1 files that were tracked in the old manifest and dropped in v2.
  - ZIP single top-level wrapper folder is stripped cleanly (`foo-1.0/foo.exe` -> `app_dir/foo.exe`), while multi-root ZIP (`bin/foo.exe` + `lib/a.dll`) keeps its structure.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly.
