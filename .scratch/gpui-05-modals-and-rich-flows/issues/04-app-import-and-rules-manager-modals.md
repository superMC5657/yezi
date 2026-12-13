# Issue 04: 存量应用导入弹窗（`AppImportModal`）与版本规则管理弹窗（`RulesManagerModal`）

Status: done
Blocked by: 01

## Summary

迁移 `gpui-baseline:src/components/AppImportModal.tsx` 与 `src/components/RulesManagerModal.tsx`，在 GPUI 中完整实现：① 多源存量应用扫描、多候选来源切换、置信度分档与一键批量纳管（ADR-0028 & ADR-0033）；② 版本控制规则（跳过版本 / 永久锁定 / 隐藏仓库）与已忽略关注提醒的集中审计和恢复（严格遵守 `docs/count-display.md` 与 `docs/notifications.md`）。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/app_import.rs`（新建）
  - `crates/yezi-gpui/src/modals/rules_manager.rs`（新建）
  - `crates/yezi-gpui/src/modals/modal_host.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **存量应用导入弹窗（`app_import.rs`，对标 `AppImportModal.tsx` & ADR-0028 / ADR-0033）**：
   - 打开即触发 `yezi_core::services::scanner::scan_and_match_local_apps()`（加载态显示扫描动效与来源说明，支持重新扫描与「管理自定义扫描路径」跳转至设置页存储分组）；
   - 按 `confidence_tier`（`high >= 0.70` 默认自动勾选、`medium >= 0.55`、`low` 默认不勾选）分组/标示每条 `AppMatchResult`：
     - 展示匹配到的精选应用图标、名称、本地版本 vs 最新目录版本、来源标签（`registry` / `scoop` / `shortcut` / `desktop` / `appimage` / `macos_app` / `portable_dir` / `custom_dir` / `npm` / `pnpm` / `yarn` / `bun`）、安装路径、匹配依据标签（`match_reasons`）；
     - 当 `alternative_sources` 非空（同一应用在多个来源被扫到，如既有系统安装又有便携版或 npm 全局包）时，提供下拉/选择器让用户切换选用哪一份来源作为纳管目标；
   - 顶部/页脚提供全选高置信、全选、取消全选；按 `docs/count-display.md` 规定：页脚摘要写叙述计数「已选 N 款」，主按钮「导入纳管」不重复挂数字；
   - 点击导入调用 `import_matched_apps(requests)`，成功后刷新 `LibraryStore.installed_apps` 与 `updates` 并通知结果。
2. **版本控制规则管理弹窗（`rules_manager.rs`，对标 `RulesManagerModal.tsx`）**：
   - 标题不挂角标（`docs/count-display.md`：数量落在 Tab 上）；
   - 顶层 `SegmentedControl` Tab：`全部`（挂总数 `<CountLabel>`）、`跳过版本`、`已锁定`、`已隐藏`、`已忽略关注`（`get_dismissed_watch_notifications`）；
   - 列表行支持一键操作：清除跳过版本（`set_app_skip_version(id, None)`）、解除锁定（`set_app_frozen(id, false)`）、取消隐藏（`set_app_hidden(id, false)`，同时触发 `CatalogStore` 刷新 `full_catalog_apps` 补回目录）、恢复关注提醒（`restore_watch_notification`）；
   - **严格遵守 `docs/notifications.md` 禁止双通道通知**：弹窗内所有规则变更反馈仅在弹窗页脚以 `<InlineNotice>` 呈现，绝不在右下角重复弹出全局 Toast。

## Acceptance Criteria

- [x] 单元测试覆盖：扫描结果默认仅勾选 `high` 置信度条目、切换 `alternative_sources` 正确更新生成 `ImportAppRequest` 的 `install_path`/`install_method`/`package_name`、规则管理 5 个 Tab 筛选与数量闭合。（`app_import_defaults_to_high_confidence_and_switches_alternative_sources`、`rules_five_tab_filtering_and_counts_close`）
- [x] 验证 `RulesManagerModal` 变更规则时仅触发弹窗页脚 `InlineNotice`（零全局 Toast 写入），且取消隐藏同步刷新 `CatalogStore.full_catalog_apps`。（`rules_manager_mutations_emit_zero_global_toasts_and_unhide_refreshes_catalog`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui modals` 通过。

## Comments

- 已在 `crates/yezi-gpui/src/modals/{app_import.rs, rules_manager.rs}` 实现存量扫描导入与 5 签规则管理弹窗。
- 本次提交中 `AppImportModal` 的 `catalog_version` 展示、目录跳转方式、`remote_url_hint` 及 `RulesManagerModal` 异步完成前关闭时机留待后续复审收口。
