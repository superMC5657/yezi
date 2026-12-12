# AGENTS.md

Guidance for coding agents working in this repository.

## Agent skills

### Issue tracker

Issues live as local markdown files under `.scratch/<feature>/` in this repo. See `docs/agents/issue-tracker.md`.

### Triage labels

The five canonical triage roles use their default label strings. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout: one `CONTEXT.md` + `docs/adr/` at the repo root. See `docs/agents/domain.md`.

## Ecosystem Repositories

- **Catalog (`superMC5657/yezi-catalog`)**: Manifest source in `config.toml` (`[catalog].default_source_url`), offline fallback `catalog.json` (ADR-0009).
- **Launchpad (`superMC5657/yezi-launchpad`)**: Local repo at `z:\web_workplace\yezi-launchpad`. Manifest source in `config.toml` (`[launchpad].default_source_url`), snapshot in `launchpad_feed_cache`, never written into catalog tables (ADR-0029).
- **Website (`superMC5657/yezi-web`)**: Local repo at `z:\web_workplace\yezi-web`. Live demo build in `vite.demo.config.ts`.

## Rules

- Don't use `find` on Windows; where you would use `find`, use `fd` instead.
- Always pass an explicit path to `rg` (e.g., `rg -n "pattern" .`).
- Docs and comments: describe what it does now, not change history; explain why only when non-obvious.
- Counts in the UI follow `docs/count-display.md`: a number attached to a label is `<CountBadge>`; never `Label ({{count}})` copy or a per-view count class. `countDisplay.test.ts` enforces this.

### Backend SSOT & Thin Shells (ADR-0037)

- All business logic, SQLite persistence, HTTP/Forge clients, caching, installation, and recommendation live exclusively in the layered backend crates under `crates/`; never add `#[cfg(feature = "tauri")]` or `#[cfg(feature = "gpui")]` forks in shared crates.
- `src-tauri` (`yezi-tauri`) and `crates/yezi-gpui` (`yezi-gpui`) are thin UI shells only: they MUST route exclusively through `yezi-core` and MUST NOT depend directly on `rusqlite`, `reqwest`, or internal child crates (`yezi-model`/`yezi-assets`/`yezi-scanner`/`yezi-net`/`yezi-db`/`yezi-desktop`/`yezi-recommend`/`yezi-catalog`). `src-tauri/src/` is restricted to its thin bridge file allowlist (`crates/yezi-core/tests/architecture_guards.rs` enforces all of these rules).
- **Crate ownership map** (place new backend code in the right layer):
  - `crates/yezi-model` — Layer 0 pure DTOs, coords, deeplink parser, version comparison, image sniff, pure helpers (zero IO/DB/HTTP/OS deps).
  - `crates/yezi-assets` — Release asset parser & ranker (mobile-universal, zero IO/DB/HTTP).
  - `crates/yezi-net` — Config (`config.toml`), `app_dirs`, `z_log`, proxy, mirror, `forge` HTTP providers, `events` (`EventHub`/`CoreEvent`), `RuntimeSignals`.
  - `crates/yezi-db` — SQLite persistence (`Database`, schema migrations, queries) & `AppError` (mobile-universal, zero tokio/desktop deps).
  - `crates/yezi-recommend` — Pure local affinity profile, featured shelves, similarity engine (mobile-universal, zero HTTP/tokio/desktop deps).
  - `crates/yezi-catalog` — Catalog management, GitHub/Forge detail & README fetch, icon pipeline, `repositories` (`DetailService`/`CardHydrator`), `oauth`, `launchpad`, `trends`, affinity sync (mobile-universal, decoupled via `CatalogHost`).
  - `crates/yezi-scanner` — Desktop-only local installed-app & Node PM scanner.
  - `crates/yezi-desktop` — Desktop-only installer/downloader (`InstallerHost`), self-update, window sizing, protocol registration, Windows auto-start.
  - `crates/yezi-core` — Unified runtime facade (`CoreRuntime`, `AppState`, `services/*`, `userdata/*`) transparently re-exporting all layers to both thin shells.
- **Backend change checklist**: expose new capabilities through `yezi-core::services` / `facades` first, wire both `src-tauri/src/commands.rs` and `crates/yezi-gpui` when user-facing, and always verify with `cargo test --workspace` (so `architecture_guards` runs alongside every crate).

### IPC Naming Convention

- Frontend request keys MUST be camelCase (`appId`, `forceRefresh`, `perPage`, `cacheKey`, `payloadJson`); backend Rust params stay snake_case bridged by `#[tauri::command(rename_all = "camelCase")]`; single-word params are exempt.
- Response/event struct fields use snake_case on both sides; keep this distinct from the request-key rule.
- Demo mock MUST be camel-only (no snake fallback in `argStr`/`argNum`); `ipcArgsNaming.test.ts` enforces `/^[a-z][a-zA-Z0-9]*$/` on all `tauriInvoke` args, `noDirectInvoke.test.ts` is recursive and bans views importing `api/client`.

## Workflow Overrides
- When executing `/implement` or `/implement-spec`, stop immediately after all tests pass and changes are committed.
- **DO NOT** run the built-in `code-review` phase or spawn review subagents at the end of `/implement`. I will run `/code-review` manually in a fresh session.
