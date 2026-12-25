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

- **Catalog (`superMC5657/yezi-catalog`)**: Manifest source in `config/yezi.toml` (`[catalog].default_source_url`), offline fallback `assets/data/catalog.json` (ADR-0009).
- **Launchpad (`superMC5657/yezi-launchpad`)**: Local repo at `z:\web_workplace\yezi-launchpad`. Manifest source in `config/yezi.toml` (`[launchpad].default_source_url`), snapshot in `launchpad_feed_cache`, never written into catalog tables (ADR-0029).
- **Website (`superMC5657/yezi-webx`)**: Local repo at `z:\web_workplace\yezi-webx`. Live demo build in `apps/tauri/vite.demo.config.ts`.

## Rules

- Keep shared brand SVGs in `assets/brand/`, generated icons in `assets/brand/icons/`, the bundled seed in `assets/data/catalog.json`, and product defaults in `config/yezi.toml`. Both shells share these files. Keep the workspace root free of images and product JSON.
- Put development guides in `docs/guides/` and link them from `docs/README.md`.
- Don't use `find` on Windows; where you would use `find`, use `fd` instead.
- Always pass an explicit path to `rg` (e.g., `rg -n "pattern" .`).
- Docs and comments: describe what it does now, not change history; explain why only when non-obvious.
- Page widths, gutters, card columns and dialog sizes follow `docs/guides/layout.md`: numbers live in `config/yezi.toml` `[layout]` as standard pixels (logical px ÷ interface scale); use the shared card grid, never a per-page column rule; dialogs pick a `ModalShell` size, never their own width or height; no `@media` width query or `vw`/`vh`. `layout.test.ts` enforces this for Tauri.
- Counts in the UI follow `docs/guides/count-display.md`: a number attached to a label is `<CountBadge>`; never `Label ({{count}})` copy or a per-view count class. `countDisplay.test.ts` enforces this.

### Dual-Shell Architecture: Tauri + GPUI (ADR-0037)

- **Core first:** before changing either shell, trace both entry points through the existing shared core. Keep rendering, interaction and view state in each UI; implement shared fetching, caching, reconciliation, lifecycle transitions and business rules once in the appropriate core layer. Both clients must use that path.
- Use Tauri behavior as the default contract. Promote a better GPUI behavior to both clients only with evidence and regression coverage showing no loss. Test the shared contract and each shell boundary, including delayed results and failures.
- The project is moving to GPUI. Its appearance and motion may differ from Tauri and take priority; behavior stays shared (ADR-0040).

- All shared backend logic lives in the layered crates under `crates/`; never add `#[cfg(feature = "tauri")]` or `#[cfg(feature = "gpui")]` forks in backend crates.
- `apps/tauri/src-tauri` (`yezi-tauri`, bin `yezi`, default `stable` channel) and `apps/gpui` (`yezi-gpui`, bin `yezi-gpui`, default `preview` channel) are thin UI shells only: they MUST call exclusively through `yezi-core` (never direct `rusqlite`, `reqwest`, or internal child crates). `apps/tauri/src-tauri/src/` is restricted to its thin bridge file allowlist.
- Expose new backend capabilities via `yezi-core::services` / `facades` first, and wire both `apps/tauri/src-tauri/src/commands.rs` and `apps/gpui` when user-facing.
- Layer placement: `yezi-model` (pure DTOs/helpers) → `yezi-assets` / `yezi-net` / `yezi-scanner` (desktop) → `yezi-db` → `yezi-recommend` / `yezi-catalog` / `yezi-desktop` (desktop) → `yezi-core` (unified facade). Keep mobile-universal crates free of desktop-only deps.

### IPC Naming Convention

- Frontend request keys MUST be camelCase (`appId`, `forceRefresh`, `perPage`, `cacheKey`, `payloadJson`); backend Rust params stay snake_case bridged by `#[tauri::command(rename_all = "camelCase")]`; single-word params are exempt.
- Response/event struct fields use snake_case on both sides; keep this distinct from the request-key rule.
- Demo mock MUST be camel-only (no snake fallback in `argStr`/`argNum`); `ipcArgsNaming.test.ts` enforces `/^[a-z][a-zA-Z0-9]*$/` on all `tauriInvoke` args, `noDirectInvoke.test.ts` is recursive and bans views importing `api/client`.
