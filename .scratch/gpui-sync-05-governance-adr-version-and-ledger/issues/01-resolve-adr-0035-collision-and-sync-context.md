# Issue 01: ADR-0035/0036 编号消歧与 `CONTEXT.md` 同步

Status: resolved
Blocked by: gpui-sync-01/05, gpui-sync-04/01

## Summary

解决 `main` 与 `gpui` 在 `ADR-0035` 上的编号冲突：将 `gpui` 的原生架构 ADR 重编号为 `ADR-0036`，原号合入并适配 `ADR-0035`（统一安装与原地更新引擎），同步更新 `docs/adr/0001`、`CONTEXT.md` 与 `.scratch/gpui-migration/map.md`，确保仓库内零死链、零过时术语。

## Scope

- Allowed to modify:
  - `docs/adr/0035-gpui-native-frontend-architecture.md` → 重命名为 `docs/adr/0036-gpui-native-frontend-architecture.md`
  - `docs/adr/0035-unified-installer-and-inplace-update-engine.md`（从 `main` 迁入并适配 `yezi-core` / `yezi-gpui` 现状）
  - `docs/adr/0001-tauri2-and-react-fluent-architecture.md`
  - `CONTEXT.md`
  - `.scratch/gpui-migration/map.md`
- Do not modify:
  - `crates/**`

## Implementation Details

1. **ADR 重编号与迁入**：
   - `git mv docs/adr/0035-gpui-native-frontend-architecture.md docs/adr/0036-gpui-native-frontend-architecture.md`，更新标题与正文编号为 `ADR-0036`。
   - 从 `git show 9d098a38:docs/adr/0035-unified-installer-and-inplace-update-engine.md` 迁入 `docs/adr/0035-unified-installer-and-inplace-update-engine.md`，将其中的 `src-tauri/src/` 路径更新为 `crates/yezi-core/src/`、`commands/installer_*` 更新为 `services/installer_*`、`src/` 前端描述更新为 `crates/yezi-gpui/src/stores/app_store/install.rs`（强类型 `InstallMode`），并准确记录 `gpui` 分支上因 `ui_prefs` 占用了 `v10` 而由 `v11` 幂等收敛 `install_scope` 与 `ui_prefs`。
2. **站内链接与 `CONTEXT.md` 同步**：
   - 更新 `docs/adr/0001-tauri2-and-react-fluent-architecture.md` 的 `Superseded by` 链接指向 `[ADR-0036](0036-gpui-native-frontend-architecture.md)`。
   - 更新 `CONTEXT.md`：核对便携版应用、统一安装与原地更新引擎（引用 ADR-0035）、推荐模块路径（`crates/yezi-core/src/recommend/`）、动态徽章短时代理（引用 ADR-0025）与 GPUI 架构（引用 ADR-0036），遵循「只描述现状、不写变更史」规范。
   - 更新 `.scratch/gpui-migration/map.md` 中对 `ADR-0035` 的引用为 `ADR-0036`。

## Acceptance Criteria

- [x] `rg -n "0035-gpui-native-frontend-architecture" docs/ CONTEXT.md AGENTS.md README*.md .scratch/gpui-migration/` 返回空；
- [x] `docs/adr/0035-unified-installer-and-inplace-update-engine.md` 与 `docs/adr/0036-gpui-native-frontend-architecture.md` 均存在且内容准确反映 `gpui` 现状；
- [x] `CONTEXT.md` 中所有引用的文件路径与 ADR 链接全部真实存在。

## Comments

- 2026-12-11 — The installer half of this issue landed early with the gpui-sync-01 review fixes: `docs/adr/0035-gpui-native-frontend-architecture.md` → `0036-…` (title, v11 schema line), `docs/adr/0035-unified-installer-and-inplace-update-engine.md` ported and adapted, ADR-0001 `Superseded by` link, ADR-0004 status note, `.scratch/gpui-migration/map.md` references, and `CONTEXT.md` entries for 已安装应用 / 便携版应用 / 安装模式 plus the installer component bullet. Still open here: `CONTEXT.md` recommend-module path (`crates/yezi-core/src/recommend/`, after gpui-sync-04/01), dynamic badge proxy (ADR-0025) and a GPUI architecture reference to ADR-0036.
- 2026-12-11 — Resolved in `gpui-sync-05` governance closure (`v0.2.7` parity with `main` `75eb5895`).
