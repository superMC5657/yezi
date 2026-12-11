# AGENTS.md

Guidance for coding agents working in this repository.

## Workspace Layout

- `crates/yezi-core`: UI-free domain engine (`db`, `forge`, `github`, `icons`, `installer`, `launchpad`, `oauth`, `proxy`, `recommend`, `repositories`, `runtime`, `scanner`, `self_update`, `services`, `trends`, `userdata`, `z_log`).
- `crates/yezi-gpui`: Native GPUI desktop client (binary `yezi`; `theme`, `i18n`, `assets`, `stores`, `components`, `views`, `modals`, `shell`, `deeplink_router`, `single_instance`).
- `xtask`: Pure-Rust automation CLI (`cargo xtask icons|sign|bundle|latest-json|bump|release`).
- `packaging/`: Brand SVG/raster/ICO/ICNS icons and platform installer templates (`windows/`, `macos/`, `linux/`).
- Root `config.toml` (SSOT runtime config, ADR-0034) and `catalog.json` (seed catalog fallback, ADR-0009).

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
- **Website (`superMC5657/yezi-web`)**: Local repo at `z:\web_workplace\yezi-web` (Live Demo is hosted from the `main` Tauri branch).

## Verification Commands

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cargo xtask icons|sign|bundle|latest-json|bump|release`

## Rules

- Don't use `find` on Windows; where you would use `find`, use `fd` instead.
- Always pass an explicit path to `rg` (e.g., `rg -n "pattern" crates/`).
- Docs and comments: describe what it does now, not change history; explain why only when non-obvious.
- Counts in the UI follow `docs/count-display.md`: a number attached to a label is `<CountBadge>`; never `Label ({{count}})` copy or a custom per-view count class. Enforced by Rust guard tests in `crates/yezi-gpui/src/components/mod.rs` and `crates/yezi-gpui/src/i18n.rs`.

## Workflow Overrides
- When executing `/implement` or `/implement-spec`, stop immediately after all tests pass and changes are committed.
- **DO NOT** run the built-in `code-review` phase or spawn review subagents at the end of `/implement`. I will run `/code-review` manually in a fresh session.
