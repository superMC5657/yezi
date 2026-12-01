# Issue 03: Repository Coordinate & `portable_dir` Matching, Multi-Source Grouping & Import Persistence

Status: ready-for-agent
Blocked by: 01, 02

## Summary

Upgrade the matching engine and scanner command handler so Node packages, `portable_dir` installs, and custom local directories match accurately with explainable confidence tiers, multi-source installs merge cleanly into a single row with switchable sources, and imported entries persist the exact `install_method` and package metadata needed by Issue 04:

1. **New High-Confidence Signals (`scanner/matcher.rs`)**:
   - `MatchReason::RepositoryCoord`: normalize `ScannedRawApp.repository_url` (and `homepage` fallback) to canonical `owner/repo` / `forge:owner/repo` and add an `by_canonical_id` lookup bucket in `CatalogMatchIndex`; exact match scores `>= 0.75` (`ConfidenceTier::High`, auto-checked), resolving mismatched package names like `opencode-ai` → `anomalyco/opencode` and `@openai/codex` → `openai/codex`.
   - `MatchReason::PortableDirId`: when `source_kind == Some(SourceKind::PortableDir)` and `registry_key` matches `sanitize_dir_name(&cat.id)` (i.e. `<owner>-<repo>`), award `>= 0.78` (`ConfidenceTier::High`, auto-checked).
   - Add `cli_command` stem matching to executable evidence when evaluating CLI tools without `repository` metadata, while keeping weak/short-name guardrails intact.
2. **Multi-Source Grouping (`scanner/matcher.rs`, `scanner/mod.rs`)**:
   - When multiple scanned entries match the same `catalog_id` (e.g., Registry/Desktop OpenCode + npm `opencode-ai`, or npm + pnpm `codex`), group by `catalog_id` into one `AppMatchResult` using deterministic source priority:
     `Registry / MacosApp / Desktop / Appimage > PortableDir / Scoop > Npm / Pnpm / Yarn / Bun > CustomDir > Shortcut`
   - Populate `alternative_sources: Vec<MatchedSourceCandidate>` with the remaining matched candidates so users can switch sources in the UI.
   - Ensure `ensure_import_path` accepts package root `install_location` (for Node PMs) and `resolved_executable_path` (for shims/binaries) without discarding valid Node packages.
3. **Command Integration & Persistence (`commands/scanner.rs`)**:
   - In `scan_and_match_local_apps`, load `portable_dir` (expanded, falling back to platform default) and `custom_scan_dirs` from DB settings and pass them into `AppScanner::scan_unmanaged_with_sources`.
   - In `import_matched_apps` / `prepare_import_records`, persist `install_method` (`"npm"` / `"pnpm"` / `"yarn"` / `"bun"` / `"portable_zip"` / `"system_import"`, validated against allowlist), store `package_name` into `InstalledApp.asset_name` for Node PMs, and store `"portable_detected"` for `portable_zip`.

## Scope

- Allowed to modify:
  - `src-tauri/src/scanner/matcher.rs`
  - `src-tauri/src/scanner/mod.rs`
  - `src-tauri/src/scanner/types.rs` (only if small helper signatures are needed)
  - `src-tauri/src/scanner/tests.rs`
  - `src-tauri/src/commands/scanner.rs`
- Do not modify:
  - `src/*` (belongs to Issue 05)
  - `src-tauri/src/installer/*` (belongs to Issue 04)

## Implementation Details

### 1. Canonical Repository & Portable ID Signals (`scanner/matcher.rs`)

- Add `SCORE_REPOSITORY_COORD: f32 = 0.78` and `SCORE_PORTABLE_DIR_ID: f32 = 0.80`.
- In `CatalogMatchIndex::build`:
  - Add `by_canonical_id: HashMap<String, usize>` mapping `cat.id.to_lowercase()` (and normalized `owner/repo` for GitHub entries) and `sanitized_portable_dirs: HashMap<String, usize>` mapping `<owner>-<repo>` (`sanitize_dir_name(&cat.id).to_lowercase()`) to entry index.
- In candidate recall (`recall_candidates`):
  - If `scanned.repository_url` yields a canonical coord, look up `by_canonical_id` and always include that candidate;
  - If `scanned.source_kind == Some(SourceKind::PortableDir)` and `scanned.registry_key` is present, look up `sanitized_portable_dirs` and include that candidate;
  - Include `scanned.cli_command` in executable stem lookup.
- In `score_pair`:
  - When `RepositoryCoord` matches: add `SCORE_REPOSITORY_COORD`, push `MatchReason::RepositoryCoord`, and **skip** `PENALTY_VARIANT_MISMATCH` (explicit repository URL removes fork ambiguity).
  - When `PortableDirId` matches: add `SCORE_PORTABLE_DIR_ID`, push `MatchReason::PortableDirId`, and **skip** `PENALTY_VARIANT_MISMATCH`.
  - Keep existing ADR-0028 boundary-safe scoring for all other signals so uncataloged packages like `typescript`, `eslint`, or `vite` never false-match.

### 2. Multi-Source Assignment & Grouping (`scanner/matcher.rs`)

- Preserve existing one-to-one invariant from the scanned item's side (each `scanned_idx` is assigned to at most one `catalog_idx`, choosing its highest-scoring `catalog_idx` in descending order of `(confidence, has_strong_identity, exact_name, name_len)`).
- On the catalog side, allow multiple distinct scanned items (from different sources or directories) that legitimately matched the same `catalog_idx` to group together under that `catalog_idx`:
  - Rank candidates within each `catalog_idx` group by `(source_priority(scanned.source_kind), confidence_bits, has_executable)`:
    - Priority 5: `Registry`, `MacosApp`, `Desktop`, `Appimage`
    - Priority 4: `PortableDir`, `Scoop`
    - Priority 3: `Npm`, `Pnpm`, `Yarn`, `Bun`
    - Priority 2: `CustomDir`
    - Priority 1: `Shortcut`
  - Primary item becomes the top-level `AppMatchResult`; remaining items (deduplicated by source + path) become `alternative_sources: Vec<MatchedSourceCandidate>`.
  - Sort final `Vec<AppMatchResult>` deterministically (e.g. descending confidence, then `catalog_id`).

### 3. Command Wiring & `prepare_import_records` (`commands/scanner.rs`)

- Define `resolve_scan_inputs(state: &AppState) -> (Option<PathBuf>, Vec<PathBuf>)`:
  - Read `portable_dir` setting (empty/absent → use `crate::installer::paths::dirs_or_fallback("x").parent()` default portable base `%LOCALAPPDATA%\Programs\z-store-apps`);
  - Read `custom_scan_dirs` JSON array setting, expand env vars, keep valid directories.
- In `prepare_import_records`:
  - Normalize `req.install_method`: allow only `"npm"`, `"pnpm"`, `"yarn"`, `"bun"`, `"portable_zip"`, or default `"system_import"` (reject or normalize unknown arbitrary strings to `"system_import"`).
  - For Node PMs (`npm` / `pnpm` / `yarn` / `bun`):
    - Validate `req.package_name` (non-empty valid npm package name — share or mirror strict npm package name validation);
    - Set `asset_name = package_name`, `asset_sha256 = "package_manager_managed"`, and fill default `uninstall_command` if absent (e.g. `format!("{} uninstall -g {}", method, pkg)`).
  - For `"portable_zip"`:
    - Set `asset_name = "portable_detected"`, `asset_sha256 = "system_verified"`.

## Acceptance Criteria

- [ ] Unit tests verify `opencode-ai` (with `repository: "https://github.com/anomalyco/opencode"`) matches `anomalyco/opencode` with `MatchReason::RepositoryCoord` and `ConfidenceTier::High`.
- [ ] Unit tests verify `@openai/codex` matches `openai/codex` with `ConfidenceTier::High`.
- [ ] Unit tests verify `<portable_dir>/anomalyco-opencode/OpenCode.exe` matches `anomalyco/opencode` with `MatchReason::PortableDirId` and `ConfidenceTier::High`.
- [ ] Unit tests verify dual-installed `opencode` (e.g. Windows `Registry` desktop app + `Npm` `opencode-ai`) collapses into 1 `AppMatchResult` with `Registry` selected by default and `Npm` inside `alternative_sources` (and vice versa when only `Npm` + `Pnpm` exist).
- [ ] Unit tests in `commands/scanner.rs` verify `prepare_import_records` persists `install_method = "npm"` and `asset_name = "@openai/codex"` for Node PM requests, and `"portable_zip"` for `PortableDir` requests.
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings` and `cargo test --manifest-path src-tauri/Cargo.toml` pass cleanly.
