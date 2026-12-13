# Issue 16: Refactor — Giant Views/Modals Split, Frontend Dedup & Data Clumps

Status: resolved
Batch: Batch 8 (GPUI Structural Refactoring；在 `15` 之后执行)
Severity: Low (S-33, S-34, S-36, S-38, S-39)
Exclusive Files:
- `crates/yezi-gpui/src/views/**`
- `crates/yezi-gpui/src/modals/**`
- `crates/yezi-gpui/src/utils/**`
- `crates/yezi-gpui/src/components/{mod.rs,markdown_view.rs}`
- `crates/yezi-gpui/src/theme/tests.rs`, `i18n.rs`（仅提取静态守卫源码扫描器共享 helper）

## Findings

1. **Possible Divergent Change：千行级视图/弹窗拆分与 17 字段表单**（S-34, S-39）
   - 千行级视图/弹窗混杂模型、异步编排与渲染：`modals/rules_manager.rs`（1,427 行）、`modals/app_import.rs`（1,382 行）、`modals/launchpad_discussion.rs`（1,351 行）、`views/featured/mod.rs`（1,187 行）、`views/categories.rs`（1,122 行）、`views/favorites/starred_feed.rs`（1,077 行）。
   - `views/pending/draft_form.rs` 手动在 3 处同步 17 个 `InputState` 字段，并用裸 `char`（`'b'`/`'c'`）表示折叠段。
2. **Possible Duplicated Code（前端公共 Helper 重复实现 & 双重内边距）**（S-33）
   - 前端大面积复制：`AppIconFrame` 路径接线（9 处）、`queue_visible_icons`（4+ 处）、Howard Hinnant 日历算法（4 处：`launchpad/sort.rs`、`installed_row.rs`、`rules_manager.rs`、`developer_profile/model.rs`）、外部打开 URL（6 处）、静态守卫源码扫描器（3 处：`theme/tests.rs`、`components/mod.rs`、`i18n.rs`）、`InstallStatus` 派生（3 处）、`now_ms`（4 处）、`is_local_library_status`/`format_bytes`/`tabular_nums`/`to_wide_null`/`platform_icon`/`host_os`/`get_app_description`/`SearchGateSlot`/`TrendGateSlot`/`StarredStore` 缓存逻辑。
   - `favorites`/`pending`/`settings` 根容器重复了 `ViewShell` 的 `.px(24).py(20)` 双重内边距。
3. **视图侧 Feature Envy、Data Clumps 与神秘命名**（S-36, S-38, S-39）
   - `views/trends/mod.rs:170-178, 349-355` 改用 `15` 提供的 `AppStore` 增量接口，消除整块克隆 `enrich_cache`；`developer_profile/` 不再跨弹窗调 `AppDetailModal::open_external`。
   - 9 处 `#[allow(clippy::too_many_arguments)]`（`markdown_view.rs:326`、`selectors.rs:685`、`search_store.rs:172`、`app_detail/header.rs:74`、`repos_list.rs:173`、`search_controller.rs:113`、`readme_section.rs:58`、`launchpad_discussion.rs:703`、`installed_row.rs:411`）。
   - `installed/mod.rs:129, 445, 568, 811` 生产点击回调调用名为 `set_search_query_for_test` 的方法。

## Acceptance Criteria

- [x] 拆分上述 6 个超千行视图/弹窗的 Model / Controller / View 职责；`draft_form.rs` 改为字段数组/映射表驱动，并用枚举替代 `char` 分段键。
- [x] 提取日历/URL/图标队列/时间/静态守卫扫描器等公共 helper，消除 `favorites`/`pending`/`settings` 双重内边距。
- [x] 消除 9 处 `#[allow(clippy::too_many_arguments)]`（改用参数结构体），完成视图侧 `enrich_cache`/`open_external` 解耦并重命名 `set_search_query_for_test`。
- [x] `cargo test --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过，且确保阶段一所有功能回归测试保持绿灯。

## Comments

- 6 个千行文件拆为 `{mod,model,view,tests}.rs` 目录模块（`mod.rs` 状态与控制器、`model.rs` 纯类型/函数、`view.rs` 渲染）：`modals/{rules_manager,app_import,launchpad_discussion}/`、`views/{featured,categories,favorites/starred_feed}/`；`draft_form.rs` 改为 `DraftField` 表驱动 16 输入 + 多行标识符，`DraftSection` 取代 `'b'`/`'c'`（持久键不变）。
- 公共 helper：`utils/time.rs`（民用历 + `now_epoch_ms/secs` + UTC 格式化）、`utils/external.rs`（外链打开，developer_profile 不再调 `AppDetailModal::open_external`）、`utils/source_scan.rs`（3 处静态守卫共享）、`IconStore::queue_row_icons`（6 处）、`AppIconFrame::icon_source`（12 处）、`KeyedGateSlot`（合并 Search/Trend 门控槽），以及 `get_app_description` / `is_local_library_status` / `tabular_nums` / `to_wide_null` 复用；移除 favorites/pending/settings 根容器重复内边距。
- 9 处 `too_many_arguments` 改为参数结构体（`SearchPageWrite`、`SidebarUpdatesInput`、`ImageRewriter`、`DetailHeaderState`、`ReadmeSectionProps`、`PublicReposListProps`、`CommentCardContext`、`RowActionFlags`）；trends 改用 `AppStore::{enrich_cache, update_enrich_cache, mark_platform_other_ids}` 与无淘汰只读缓存查询；`set_search_query_for_test` → `set_search_query`。
- 有意保留：两份 `format_bytes` 输出格式不同、launchpad 卡片按别名匹配派生安装态、`preview_lane` 仅接远端图标，合并会改变现有行为。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（core 1050、gpui 202 等全部通过）。
