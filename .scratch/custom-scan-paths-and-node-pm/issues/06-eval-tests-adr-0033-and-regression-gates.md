# Issue 06: Real Catalog Eval Suite, ADR-0033, `CONTEXT.md` Sync & Full Regression Gates

Status: ready-for-agent
Blocked by: 01, 02, 03, 04, 05

## Summary

Lock precision and recall against the real `catalog.json` with adversarial and multi-source evaluation tests, document the finalized architecture contract in **ADR-0033**, cross-reference it in `CONTEXT.md`, and run all Rust, TypeScript, Vitest, and Demo build verification gates.

## Scope

- Allowed to modify:
  - `src-tauri/src/scanner/matcher_eval_tests.rs`
  - `docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md` (new file)
  - `CONTEXT.md` (minimal §35 cross-reference update to ADR-0033)
- Do not modify:
  - Core application logic unless fixing an issue uncovered by the eval suite or regression gates (if non-trivial changes are needed, document them first).

## Implementation Details

### 1. Real Catalog Adversarial & Recall Eval Suite (`src-tauri/src/scanner/matcher_eval_tests.rs`)

Add deterministic evaluation tests loaded against real `catalog.json`:

1. **Zero False Positives on Uncataloged Global Node Packages**:
   - Feed common uncataloged global packages (`typescript`, `eslint`, `prettier`, `npm-check-updates`, `nodemon`, `tsx`, `ts-node`, `pnpm`, `yarn`, `corepack`, `@anthropic-ai/sdk` or generic tools without catalog entries) and verify **0** false matches against `catalog.json`.
2. **High-Confidence Recall for Real Ecosystem CLI Tools**:
   - `opencode-ai` (repo `https://github.com/anomalyco/opencode.git`, bin `opencode`) → matches `anomalyco/opencode` with `ConfidenceTier::High` and `MatchReason::RepositoryCoord`;
   - `@openai/codex` (repo `git+https://github.com/openai/codex.git`, bin `codex`) → matches `openai/codex` with `ConfidenceTier::High` and `MatchReason::RepositoryCoord`;
   - `<portable_dir>/anomalyco-opencode/OpenCode.exe` → matches `anomalyco/opencode` with `ConfidenceTier::High` and `MatchReason::PortableDirId`.
3. **Dual-Install Grouping & Non-Interference**:
   - Feed both Registry `OpenCode` desktop and `Npm` `opencode-ai` in the same scan batch → verify 1 merged `AppMatchResult` for `anomalyco/opencode` with `Registry` selected and `Npm` present in `alternative_sources`, and verify neither item spills over to an unrelated catalog entry.

### 2. Architecture Decision Record & Domain Doc Sync

- Author `docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md` recording:
  - Four-source discovery architecture (`system` + built-in `portable_dir` + zero-subprocess Node PM + user `custom_scan_dirs` with 4 layout heuristics);
  - `RepositoryCoord` & `PortableDirId` signals and multi-source grouping (`alternative_sources`);
  - Node PM lifecycle split (`npm`/`pnpm`/`yarn`/`bun` registry check + arg-array upgrade/uninstall + `package.json` refresh sync + home-dir terminal launch);
  - Security & non-destruction boundaries (no `--version` execution during scan, no `.npmrc` `_authToken` access, no `rm -rf` on external custom directories, drive/system path validation, ADR-0004 boundary clarification).
- Update `CONTEXT.md` §35 (`存量应用管理`) to reference ADR-0028 and ADR-0033 concisely without altering unrelated sections.

### 3. Full Verification Gates

Run and confirm zero warnings / zero failures across all gates:
- `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings`
- `cargo test --manifest-path src-tauri/Cargo.toml`
- `npx tsc --noEmit`
- `npx vitest run`
- `npx vite build --config vite.demo.config.ts`

## Acceptance Criteria

- [ ] `matcher_eval_tests.rs` passes all new Node PM / `portable_dir` / dual-install / zero-false-positive eval tests against real `catalog.json`.
- [ ] `docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md` exists and accurately matches the implemented behavior and `CONTEXT.md` §35 references ADR-0033.
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings` exits 0.
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0.
- [ ] `npx tsc --noEmit`, `npx vitest run`, and `npx vite build --config vite.demo.config.ts` all exit 0.
