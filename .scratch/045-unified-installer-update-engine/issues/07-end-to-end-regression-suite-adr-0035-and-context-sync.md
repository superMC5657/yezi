# Issue 07: End-to-End Regression Suite, ADR-0035 & `CONTEXT.md` Synchronization

Status: ready-for-agent
Blocked by: 05, 06

## Summary

Verify the entire unified install & in-place update engine end-to-end across realistic local-server & filesystem fixtures, codify the architectural contract in **ADR-0035**, and synchronize `CONTEXT.md` so documentation and tests stay in lockstep with code:

1. **End-to-End Integration Regression Suite (`src-tauri/src/installer/engine_e2e_tests.rs`)**: Exercise real local HTTP download (`test_support::serve`), SHA-256 verification, planning, atomic disk placement, SQLite persistence, and uninstall safety across all core scenarios.
2. **ADR-0035 (`docs/adr/0035-unified-installer-and-inplace-update-engine.md`)**: Document the single-component `src-tauri/src/installer/` architecture, `InstallScope` ownership model, Windows `.exe` dual-stage classification, asset affinity fail-closed rule, in-place atomic update & user-data preservation semantics, external package-manager guardrails, and explicit amendments to ADR-0004.
3. **`CONTEXT.md` Synchronization**: Update `CONTEXT.md` Domain Glossary and Architectural Invariants (§二.2) to reflect the unified `src-tauri/src/installer/` component, `InstallScope`, Windows `PortableBinary`, managed Linux AppImage, `rpm -U`, and ADR-0035.

## Scope

- Allowed to modify:
  - `src-tauri/src/installer/engine_e2e_tests.rs` (new file)
  - `src-tauri/src/installer/mod.rs` (register `#[cfg(test)] mod engine_e2e_tests;`)
  - `docs/adr/0035-unified-installer-and-inplace-update-engine.md` (new file)
  - `CONTEXT.md`
- Do not modify:
  - Production logic unless a regression test exposes a genuine bug in Issues 01–06 (if so, fix minimally and record in `## Comments`).

## Implementation Details

### 1. End-to-End Regression Suite (`src-tauri/src/installer/engine_e2e_tests.rs`)

Build self-contained temp-directory + in-memory SQLite + mock HTTP tests (zero real internet access, zero mutation of host user directories) covering:

1. **`jbgit` single-file `.exe` update in shared `D:\bin` (simulated temp shared dir)**:
   - Pre-populate temp `shared_bin/jbgit.exe` (v1) + sibling `shared_bin/rg.exe` + `installed_apps` row (`install_method = "system_import"`, `install_path = shared_bin/jbgit.exe`, `version = "1.0.0"`).
   - Serve v2 Release with both `jbgit-setup.exe` AND `jbgit-windows-amd64.exe` (synthetic PE CUI binary, with matching SHA-256 checksum manifest) + `jbgit-linux-amd64`.
   - Run update -> assert:
     - `shared_bin/jbgit.exe` now contains v2 bytes (exact filename preserved!).
     - `shared_bin/rg.exe` is untouched.
     - `yezi-apps` directory was NOT created.
     - `installed_apps` row retains `install_path == shared_bin/jbgit.exe`, `install_scope == "external_inplace"`, `version == "2.0.0"`.
     - Subsequent `uninstall` rejects auto-deleting `shared_bin/jbgit.exe` and leaves `shared_bin/` untouched!
2. **`jbgit` single-file update from ZIP archive in shared dir**:
   - Serve v2 Release containing `jbgit-2.0.0-win64.zip` (`jbgit-2.0.0/jbgit.exe` + `jbgit-2.0.0/README.md`).
   - Run update -> assert `shared_bin/jbgit.exe` is atomically replaced with v2, `README.md` is NOT dropped into `shared_bin/`, and sibling tools survive.
3. **External dedicated portable directory update with user data**:
   - Pre-populate `MyApps/jbgit/jbgit.exe` (v1) + `MyApps/jbgit/config.yaml` + `MyApps/jbgit/data/history.db`.
   - Serve v2 multi-file ZIP (`jbgit.exe` + `helper.dll`).
   - Run update -> assert `jbgit.exe` updated, `helper.dll` added, `config.yaml` and `data/history.db` preserved verbatim, `install_scope == "external_inplace"`.
4. **YeZi-owned portable directory update with `.yezi-manifest.json` user-data preservation**:
   - Fresh install v1 ZIP (`app.exe`, `old-plugin.dll`) into temp `portable_dir/owner-app/`.
   - User creates `config.json` and `data/state.db` inside `portable_dir/owner-app/`.
   - Update to v2 ZIP (`app.exe`, `new-plugin.dll`) -> assert `app.exe` updated, `old-plugin.dll` removed, `new-plugin.dll` added, `config.json` and `data/state.db` preserved, and `uninstall` cleanly removes `portable_dir/owner-app/`.
5. **Format mismatch fail-closed test**:
   - Existing `ExternalSingleBinary` (`shared_bin/jbgit.exe`), v2 Release only ships `jbgit-setup.exe` (MSI/Setup) -> update returns `IncompatibleUpdateFormat` error, `shared_bin/jbgit.exe` untouched, `yezi-apps` not created.
6. **External package-manager guard test**:
   - Existing path inside `.../scoop/apps/jbgit/current/jbgit.exe` or `.../Cellar/jbgit/1.0/bin/jbgit` -> update returns `BlockedByExternalPm` with exact `scoop update` / `brew upgrade` guidance and performs zero network downloads or disk writes.
7. **Cross-platform layout tests (running on all OSes)**:
   - macOS `~/Applications/Foo.app` updated in-place from `.app.zip` (not copied to `/Applications`).
   - Linux `~/Applications/Obsidian-1.7.0.AppImage` updated in-place preserving exact path & filename, and fresh AppImage install lands inside managed `portable_dir` without spawning the binary.
8. **Concurrent lock test**:
   - Two overlapping operations for the same `app_id` reject the second with the concurrency lock error.

### 2. Author ADR-0035 (`docs/adr/0035-unified-installer-and-inplace-update-engine.md`)

Follow the repo's ADR format (`状态 / 日期 / 关联 / 背景 / 决策 / 权衡与后果`):
- State explicitly how ADR-0035 consolidates all install/update/uninstall/download orchestration into `src-tauri/src/installer/`.
- Explicitly flag the 4 amendments to ADR-0004 (Windows `PortableBinary`, Linux `rpm -U`, Linux managed/in-place `AppImage`, macOS DMG `/Applications` -> `~/Applications` fallback & in-place `.app` swap).
- Document `InstallScope`, asset affinity fail-closed policy, external PM guardrails, `.yezi-manifest.json`, and external dedicated dir safe overlay.
- Follow `AGENTS.md`: describe what the system does now, not change history; explain why only when non-obvious.

### 3. Synchronize `CONTEXT.md`

- Update **便携版应用 (`Portable App`)** entry in §一 Domain Glossary (noting Windows single-file `portable_binary` support, `.yezi-manifest.json` user-data preservation, and managed Linux `AppImage`).
- Add concise glossary entry for **安装归属域 (`InstallScope`)** if needed, or incorporate cleanly under **已安装应用 (`InstalledApp`)**.
- Update §二.2 Architectural Invariants to note that the entire install/update/uninstall/download lifecycle is consolidated inside `src-tauri/src/installer/` (`InstallEngine`, `plan`, `inplace`, `platform`, `uninstall`, `download`, `managed`, `node_pm`) with thin command wrappers in `src-tauri/src/commands/installer_*.rs` (referencing ADR-0035).

## Acceptance Criteria

- [ ] All 8 end-to-end integration test groups in `engine_e2e_tests.rs` pass under `cargo test --manifest-path src-tauri/Cargo.toml`.
- [ ] `docs/adr/0035-unified-installer-and-inplace-update-engine.md` exists, follows repo ADR format, and explicitly lists ADR-0004 amendments.
- [ ] `CONTEXT.md` accurately reflects the unified `src-tauri/src/installer/` component and ADR-0035 without contradicting any other ADR.
- [ ] Full verification passes:
  - `cargo test --manifest-path src-tauri/Cargo.toml`
  - `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
  - `npx vitest run`
  - `npm run build`
