# Issue 01: Installer Domain Model, `install_scope` SQLite Migration & Windows `.exe` Disambiguation

Status: ready-for-agent
Blocked by: none

## Summary

Establish the domain types, SQLite persistence migration, and dual-layer Windows `.exe` classification foundation required by the unified installer & in-place update engine:

1. **Core Domain Types (`installer/mod.rs`, `models.rs`)**: Introduce `InstallMode` (`Install`, `Update`, `Auto`), `InstallScope` (`YeziPortable`, `ExternalInplace`, `SystemInstaller`, `MacosApp`, `NodePm`), and `ExternalPmKind` (`Scoop`, `Homebrew`, `Flatpak`, `Snap`, `Nix`), plus backward-compatible `install_scope: String` on `InstalledApp`.
2. **SQLite Schema Migration v10 (`db/schema.rs`, `db/apps.rs`)**: Bump `CURRENT_USER_VERSION` from `9` to `10`, add `install_scope TEXT NOT NULL DEFAULT ''` to `installed_apps` via `ensure_column`, and update `INSTALLED_COLS` / `row_to_installed` / `save_installed_app`.
3. **Stage 2 Windows Standalone `.exe` Classification (`release_assets/single.rs`, `release_assets/context.rs`)**: Detect standalone Windows single-file binaries (`-portable.exe` or cross-OS bare binary peers like `jbgit-windows-amd64.exe` alongside `jbgit-linux-amd64` / `jbgit-darwin-arm64`) as `AssetKind::PortableBinary` (`os = windows`) instead of unconditionally classifying every `.exe` as `SetupExe`.
4. **PE Installer Signature & Subsystem Sniffer (`installer/pe_sniff.rs`)**: Expand setup detection beyond NSIS/Inno to cover WiX Burn, Squirrel/Velopack, InstallShield, 7z/WinRAR SFX, PE VersionInfo installer strings, and PE Optional Header `Subsystem` (`CUI = 3` vs `GUI = 2`) using pure byte parsing (zero process execution, cross-platform unit-testable).

## Scope

- Allowed to modify:
  - `src-tauri/src/models.rs`
  - `src-tauri/src/db/schema.rs`
  - `src-tauri/src/db/schema_tests.rs`
  - `src-tauri/src/db/apps.rs`
  - `src-tauri/src/db/tests.rs`
  - `src-tauri/src/installer/mod.rs`
  - `src-tauri/src/installer/pe_sniff.rs` (new file)
  - `src-tauri/src/installer/executor.rs` (delegate `sniff_setup_kind*` to `pe_sniff` while keeping public signatures compatible)
  - `src-tauri/src/installer/executor_portable.rs` (preserve `.exe` extension in `clean_portable_binary_name` for Windows standalone binaries)
  - `src-tauri/src/installer/executor_portable_tests.rs`
  - `src-tauri/src/release_assets/single.rs`
  - `src-tauri/src/release_assets/context.rs`
  - `src-tauri/src/release_assets/eval_tests.rs`
- Do not modify:
  - `src-tauri/src/commands/*` (belongs to Issue 05)
  - `src-tauri/src/installer/plan.rs` (belongs to Issue 02)
  - `src-tauri/src/installer/inplace.rs` (belongs to Issue 03)
  - `src/*` (belongs to Issue 06)

## Implementation Details

### 1. Domain Enums & `InstalledApp.install_scope` (`installer/mod.rs`, `models.rs`)

- In `src-tauri/src/installer/mod.rs`, define:
  - `InstallMode`: `Install`, `Update`, `Auto` with `from_opt(raw: Option<&str>) -> Self` (`"install"` -> `Install`, `"update"` -> `Update`, otherwise `Auto`).
  - `InstallScope`: `YeziPortable` (`"yezi_portable"`), `ExternalInplace` (`"external_inplace"`), `SystemInstaller` (`"system_installer"`), `MacosApp` (`"macos_app"`), `NodePm` (`"node_pm"`), with `as_str(&self) -> &'static str` and `from_db(raw: &str) -> Option<Self>`.
  - `ExternalPmKind`: `Scoop`, `Homebrew`, `Flatpak`, `Snap`, `Nix`.
- In `src-tauri/src/models.rs`, add `#[serde(default, skip_serializing_if = "String::is_empty")] pub install_scope: String` to `InstalledApp`. Update any struct literals in tests/codebase inside this issue's scope to initialize `install_scope: String::new()` (or keep `#[serde(default)]` and add the field across all `InstalledApp` constructors in `src-tauri/src/` where needed for compilation).
  - Note: If Rust compilation requires updating `InstalledApp { ... }` struct literals in other `src-tauri/src/` files (e.g., `commands/installer_install.rs`, `commands/installer_uninstall.rs`, `commands/scanner.rs`, tests), add `install_scope: String::new()` cleanly without changing their business logic.

### 2. SQLite Schema Migration v10 (`db/schema.rs`, `db/apps.rs`)

- Bump `CURRENT_USER_VERSION` in `src-tauri/src/db/schema.rs` from `9` to `10`.
- Include `install_scope TEXT NOT NULL DEFAULT ''` in `CREATE TABLE IF NOT EXISTS installed_apps (...)`.
- Add migration step `9 => { self.ensure_column("installed_apps", "install_scope", "ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT ''")?; }` in `run_migrations`.
- Update `INSTALLED_COLS`, `row_to_installed`, and `save_installed_app` in `src-tauri/src/db/apps.rs` to read/write `install_scope`.

### 3. Windows Standalone `.exe` Classification (`release_assets/single.rs`, `context.rs`)

- In `src-tauri/src/release_assets/single.rs`:
  - Add helper `has_explicit_installer_keyword(stem_lower: &str) -> bool` checking word/segment markers: `setup`, `installer`, `install`, `bootstrapper`, `websetup`, `sfx`, or `.paf.exe`.
  - When `n.ends_with(".exe")` and `!has_explicit_installer_keyword(stem)`:
    - If stem has explicit standalone portable suffix (`-portable`, `_portable`, `.portable`), classify as `AssetKind::PortableBinary` (`DetectedOs::Windows`, `OsConfidence::Hard`).
    - Otherwise keep `AssetKind::SetupExe` in Stage 1 so Stage 2 context or post-download PE sniffing can promote it safely.
- In `src-tauri/src/release_assets/context.rs`:
  - Add a Pass in `refine_release_context`: collect `template_key`s of valid Unix `PortableBinary` assets (`os == Linux || os == MacOS`).
  - For any Windows `.exe` asset (`kind == SetupExe`, `os == Windows`) whose filename has `!has_explicit_installer_keyword(&stem)` and whose `template_key` matches a Unix `PortableBinary` in the same Release (e.g., `jbgit-windows-amd64.exe` paired with `jbgit-linux-amd64` and `jbgit-darwin-arm64`), promote `cls.kind = AssetKind::PortableBinary`.
- In `src-tauri/src/installer/executor_portable.rs`:
  - Update `clean_portable_binary_name(raw_filename: &str) -> String` so `.exe` extension is stripped before cleaning platform/arch/version tokens and re-appended afterward (e.g., `jbgit-v1.2.0-windows-amd64.exe` -> `jbgit.exe`, `yt-dlp_x86.exe` -> `yt-dlp.exe`), while Unix extensionless binaries behave identically to before (`herdr-linux-aarch64` -> `herdr`). Include `"win"`, `"win64"`, `"win32"`, `"windows"`, `"msvc"`, `"mingw"` in platform token stripping ONLY when `.exe` was present or adjacent to known platform tokens so existing Unix tests stay green.

### 4. PE Installer Signature & Subsystem Sniffer (`installer/pe_sniff.rs`)

- Create `src-tauri/src/installer/pe_sniff.rs` (pure byte parser, compiled on all platforms):
  - `pub enum InstallerSignature { Nsis, Inno, WixBurn, SquirrelVelopack, InstallShield, Sfx, VersionInfoInstaller, None }`
  - `pub enum PeSubsystem { Gui, Cui, Other(u16), Unknown }`
  - `pub struct ExeInspection { pub signature: InstallerSignature, pub subsystem: PeSubsystem, pub is_pe: bool }`
  - `parse_pe_subsystem(bytes: &[u8]) -> (bool, PeSubsystem)`:
    - Validate DOS header `MZ`, read `e_lfanew` at offset `0x3C`, validate `PE\0\0`, read Optional Header magic (`0x10B` PE32 -> Subsystem at optional_header + 68; `0x20B` PE32+ -> Subsystem at optional_header + 68), map `2 => Gui`, `3 => Cui`. Bounds-checked, never panics on truncated/malformed input.
  - `inspect_exe_bytes(bytes: &[u8]) -> ExeInspection`:
    - Scan buffer for installer markers: `NullsoftInst`, `Inno Setup`/`InnoSetup`/`jr.Inno`, `.wixburn`/`WixBundle`, `SquirrelAwareVersion`/`velopack`, `InstallShield`, `;!@Install@!UTF-8!`, `WinRAR SFX`.
    - Scan UTF-16LE / ASCII strings for PE VersionInfo installer hints (`Setup`, `Installer` immediately following `FileDescription` / `ProductName` / `InternalName`).
  - `inspect_exe_file(path: &Path) -> ExeInspection`: read up to 512 KiB from file head (plus tail 64 KiB for SFX/overlay markers if file > 512 KiB) and run `inspect_exe_bytes`.
  - Keep `executor::sniff_setup_kind` / `sniff_setup_kind_from_file` wired to `pe_sniff` for backward compatibility.

## Acceptance Criteria

- [ ] SQLite migration test in `db/schema_tests.rs` verifies v9 -> v10 migration adds `install_scope` with default `''` without losing existing `installed_apps` rows, and round-trips `install_scope` via `save_installed_app` / `get_installed_app`.
- [ ] `release_assets` tests verify: `jbgit-windows-amd64.exe` alongside `jbgit-linux-amd64` is promoted to `PortableBinary` (`windows`); `jbgit-setup-amd64.exe` remains `SetupExe`; `tool-portable.exe` is `PortableBinary`; `clean_portable_binary_name("jbgit-v1.2.3-windows-amd64.exe") == "jbgit.exe"`.
- [ ] `pe_sniff` unit tests (running on all OSes) verify: synthetic PE32 / PE32+ headers parse `Gui (2)` vs `Cui (3)` accurately; truncated/non-PE bytes return `is_pe = false, Unknown` without panic; NSIS, Inno, WiX Burn, Squirrel/Velopack, 7z SFX signatures are accurately detected.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` passes cleanly with zero warnings.
