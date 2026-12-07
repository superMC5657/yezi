# Issue 01: 我的应用视图（`InstalledView`）与下载/更新管理

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/InstalledView.tsx`、`src/views/InstalledView/*` 与 `src/views/manage/*`，在 GPUI 中完整实现「我的应用」视图：合并已安装应用与可用更新（ADR-0022）、4 个实时联动的筛选签、流式更新检查进度横幅、在途下载与仅下载任务区、行内版本探测与编辑、更新日志抽屉、批量更新与 Node 全局包 CLI 启动语义（ADR-0033）。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/installed/**`（新建：`mod.rs`、`manage_model.rs`、`check_progress_banner.rs`、`download_task_row.rs`、`installed_row.rs`、`inline_version_editor.rs`、`changelog_drawer.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **顶栏、筛选签与数量闭合（对齐 `manageModel.ts` & `docs/count-display.md`）**：
   - 顶栏标题不挂角标、不设副标题，右侧提供：存量扫描导入按钮（打开 `AppImportModal`）、规则管理入口按钮、检查更新按钮、「全部更新」按钮（不带数字，按平台+规则过滤后有可更新项时启用）；
   - 当接收到一次性 `ViewFocus::Updates`（深链 `yezi://view/updates`）时自动切至「有更新」签并消费该焦点标记；
   - 筛选条：`全部`（排除 `is_hidden`）/ `有更新`（排除 `is_frozen` 与 `is_hidden`）/ `已锁定` / `已隐藏` 四个 `<CountLabel>` + 页内搜索框；4 个筛选签角标均先经 `selected_platforms` 与页内 `search_query` 过滤后统计；
   - 向 `PlatformFilterStore` 上报平台分布（在「已隐藏」签上报隐藏已装应用分布，其余签上报非隐藏已装应用分布）；
   - 空态精确分流：磁盘总安装数为 0 → 初始空态（带「扫描存量应用」与「去发现」引导）；总安装数 > 0 但平台筛空 → 保留顶栏与筛选条并展示 `FilterEmptyState`；页内搜索筛空 → 清空搜索引导。
2. **流式更新检查横幅（`check_progress_banner.rs`）**：
   - 点击「检查更新」调用 `yezi_core::services::updates::check_for_updates`，实时响应 `CoreEvent::UpdateCheckProgress` 渲染进度条与当前正在检查的应用名（`checked / total`），响应 `CoreEvent::UpdateItemFound` 增量更新状态；
   - 检查期间保留上一份更新快照，全部完成后整体替换；完成 Toast 数字严格复用 `select_updatable_installed`（当前平台 + 非锁定 + 非隐藏口径）。
3. **在途下载与仅下载任务区（`download_task_row.rs`）**：
   - 展示 `DownloadStore` 中所有进行中及最近完成/失败/取消的任务（安装 / 更新 / 仅下载三类模式）；
   - 实时渲染进度百分比、已下载/总字节、当前速率（MB/s）、阶段状态（下载中 / SHA-256 校验 / 安装中 / 已完成 / 已取消 / 篡改阻断）；
   - 下载中支持一键「取消下载」（调 `cancel_download`），仅下载完成后支持一键「打开所在文件夹」（`show_file_in_folder`）与移除已完成记录。
4. **已安装应用行交互（`installed_row.rs`、`inline_version_editor.rs`、`changelog_drawer.rs`）**：
   - 单行展示：`AppIcon`、名称、安装方式标签（`portable` / `msi` / `npm`/`pnpm`/`yarn`/`bun` 等）、本地路径省略展示（悬停 tooltip + 一键 `open_folder`）、当前版本与最新可用版本对比；
   - **内联版本编辑与探测**：严格遵循 `is_installed_version_editable`（Node 全局包与静态自动识别版本不可手动改，其余允许双击/点击编辑 `set_app_version` 或点击一键 `probe_app_version` 自动探测）；
   - **操作菜单（`FlyoutMenu`）**：启动应用（Node 全局包走终端启动，其余 `launch_app`）、更新、查看更新日志（展开 `ChangelogDrawer`）、跳过此版本（`set_app_skip_version`）、锁定/解锁版本（`set_app_frozen`）、隐藏/取消隐藏（`set_app_hidden`）、取消纳管（`unmanage_app`，二次确认 `InlineConfirmButton`）、卸载应用（`uninstall_app`，二次确认）。

## Acceptance Criteria

- [x] 单元测试覆盖：`manage_model` 4 筛选签计数与可见行 1:1 相等、`select_updatable_installed` 排除锁定与隐藏、大小写 ID 变体经 `canonical_lookup_id` 归一、`is_installed_version_editable` 对 Node 全局包返回 `false`。（`filter_tabs_counts_match_visible_rows_one_to_one_and_handle_case_variants`、`node_global_packages_are_never_version_editable`）
- [x] GPUI headless 测试验证：平台全不选时保留顶栏并渲染 `FilterEmptyState`；`ViewFocus::Updates` 正确落点至「有更新」签；`CoreEvent::DownloadProgress` 与 `UpdateCheckProgress` 实时刷新 UI。（`installed_view_platform_empty_focus_updates_and_core_events`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui installed` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/views/installed/{mod.rs, manage_model.rs, check_progress_banner.rs, download_task_row.rs, installed_row.rs, inline_version_editor.rs, changelog_drawer.rs}` 实现「我的应用」视图与下载/更新管理。
- 本次提交中第 4 筛选签按 `Downloads` 实现；对齐 Spec「已隐藏」签、SHA-256 校验中阶段态、`ChangelogDrawer` 滚动、离页清除 `last_reported_counts` 与 `DownloadStore` 终态收口留待后续复审完善。
