# Issue 03: 全工作区门禁回归与多版本升级桥最终签收

Status: resolved
Blocked by: 02

## Summary

在全部 5 个 `gpui-sync` Spec 落地后执行完整工作区质量门禁与跨版本 SQLite 升级桥最终回归验证，确保 `gpui` 分支在功能、架构、测试与代码卫生上全面追平 `main` `v0.2.7` 且零回归。

## Scope

- Allowed to modify:
  - 若门禁暴露零星格式/Clippy/测试夹具问题，允许在对应 crate 做最小修补
  - `crates/yezi-core/tests/tauri_upgrade_bridge.rs`（如需补充最终跨版本升级桥断言）
  - `.scratch/gpui-sync-05-governance-adr-version-and-ledger/spec.md`（记录最终签收状态与命令结果）
- Do not modify:
  - 新增与同步无关的特性改动

## Implementation Details

1. **执行全部标准验证命令（见 `AGENTS.md`）**：
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
2. **关键不变量核查**：
   - **升级桥三路径**：验证 `v9`（Tauri v0.2.4）、`v10-main`（Tauri v0.2.5–v0.2.7 含 `install_scope` 无 `ui_prefs`）与 `v10-gpui`（GPUI preview 含 `ui_prefs` 无 `install_scope`）→ `v11` 均无损迁移。
   - **架构守卫测试**：确认 `static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client`、`static_guard_count_display_forbids_custom_count_badges_and_parenthesized_counts`、`static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table`、`locales_parse_and_have_exact_key_parity` 与 `source_i18n_keys_exist_in_both_locales` 全部通过。
   - **跨分支二次比对**：再次检查 `git log --oneline b9820787..main` 确认无遗漏提交。

## Acceptance Criteria

- [x] `cargo fmt --all -- --check` 退出码 0；
- [x] `cargo clippy --workspace --all-targets -- -D warnings` 退出码 0；
- [x] `cargo test --workspace` 退出码 0（包含 `yezi-core`、`yezi-gpui`、`xtask` 及 `tauri_upgrade_bridge` 集成测试）；
- [x] `gpui-sync-01..05` 全部工单闭环，无未追踪的 `main` 缺口。

## Comments

- 2026-12-11 — Resolved in `gpui-sync-05` governance closure (`v0.2.7` parity with `main` `75eb5895`).
