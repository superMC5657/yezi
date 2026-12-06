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
- **Website (`superMC5657/yezi-web`)**: Local repo at `z:\web_workplace\yezi-web`.

## Rules

- Don't use `find` on Windows; where you would use `find`, use `fd` instead.
- Always pass an explicit path to `rg` (e.g., `rg -n "pattern" crates/`).
- Docs and comments: describe what it does now, not change history; explain why only when non-obvious.
- Counts in the UI follow `docs/count-display.md`: a number attached to a label is `<CountBadge>`; never `Label ({{count}})` copy or a per-view count class. Enforced by `yezi-gpui` guard tests (Group 2 Issue 03/04).

## Workflow Overrides
- When executing `/implement` or `/implement-spec`, stop immediately after all tests pass and changes are committed.
- **DO NOT** run the built-in `code-review` phase or spawn review subagents at the end of `/implement`. I will run `/code-review` manually in a fresh session.
