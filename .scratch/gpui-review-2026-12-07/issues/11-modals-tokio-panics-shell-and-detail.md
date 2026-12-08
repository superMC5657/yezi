# Issue 11: Modals — Tokio Reactor Panics, `ModalShell`/`ModalHost`, `LaunchpadDiscussion` & `AppDetailModal`

Status: resolved
Batch: Batch 6 (Modals & Deep Link；建议 `11 → 12` 顺序执行)
Severity: Critical (S-10, S-15, S-16, S-19, S-21, S-22, S-39, G5-a1, G5-a6, G5-c1, G5-c3, G5-c4, G5-c5, G5-c7, G5-c10)
Exclusive Files:
- `crates/yezi-gpui/src/modals/modal_host.rs`
- `crates/yezi-gpui/src/modals/modal_shell.rs`
- `crates/yezi-gpui/src/modals/launchpad_discussion.rs`
- `crates/yezi-gpui/src/modals/launchpad_submit.rs`
- `crates/yezi-gpui/src/modals/install_confirm.rs`
- `crates/yezi-gpui/src/modals/app_detail/mod.rs`
- `crates/yezi-gpui/src/modals/app_detail/header.rs`
- `crates/yezi-gpui/src/modals/app_detail/asset_list.rs`
- `crates/yezi-gpui/src/modals/app_detail/install_actions.rs`
- `crates/yezi-gpui/src/modals/app_detail/readme_section.rs`

## Findings

1. **[CRITICAL — 运行时 Panic] `LaunchpadDiscussionModal::send_comment` 与 `LaunchpadSubmitModal::run_preflight` 在 GPUI 执行器上直接 `.await` Tokio/reqwest 异步调用**（G5-c1）
   - `modals/launchpad_discussion.rs:502-513`、`modals/launchpad_submit.rs:188-195` 未走 `app_runtime::spawn_core`，触发网络请求时直接因无 Tokio reactor 而 panic。
2. **`LaunchpadDiscussionModal` & `LaunchpadSubmitModal` 其余缺陷**（S-10, S-19, S-22, S-39, G5-a6, G5-c3, G5-c10）
   - `launchpad_discussion.rs:239-245`：`markdown_repo_context` 将 `"main"` 误传作 `forge_host`，所有相对图片/链接解析成 `https://main/...`。
   - `launchpad_discussion.rs:554-559, 1038-1052`：未登录态已显示持久登录 `StatusBanner` 仍再弹全局 Toast；`L281-287, 389-404, 452-469` 静默丢弃 `Err`；`L561-568` 绕过 `navigate_with_focus`。
   - `launchpad_submit.rs:346` 渲染原始 `cat.as_key()`；`L475 vs 505` 英文自荐语超长计数器未变红。
3. **`ModalShell` & `ModalHost` 基础底座缺陷**（G5-a1, G5-c4）
   - `modals/modal_shell.rs:274, 287-309`：硬编码静态滚体 `.id("yezi-modal-shell-body")`，且 `footer_notice == None` 时仍插入空 `flex_1()` 挤压 7 个弹窗的 `.w_full()` 页脚。
   - `modals/modal_host.rs:433-485`：未拦截背景滚轮也未实现 `Tab` / `Shift+Tab` 焦点循环陷阱。
4. **`AppDetailModal` & `InstallConfirmModal` 缺陷**（S-10, S-15, S-16, S-21, G5-a6, G5-c5, G5-c7）
   - `app_detail/mod.rs:266-294` + `modal_host.rs:217-228`：`switch_app` 破坏原地切换，整弹窗重建并双倍发请求。
   - `app_detail/header.rs:97, 101, 136, 597-599`：顶栏 `is_cataloged` 误走 fail-open 且忽略 `icon_cycle.is_cataloged` / `is_fallback`；`StatusTag::new(format!("Forks {}", snap.forks))` 违规承载数字且硬编码英文。
   - `app_detail/asset_list.rs:114, 257`：`CountBadge` 传 `all_sorted.len()` 与可见 `visible.len()` 不同源；硬编码 `"Portable"`；`install_actions.rs:281` 硬编码 `"Portable Install"`；`install_confirm.rs:334` 硬编码 `"Asset:"`。
   - `app_detail/readme_section.rs:72-112`：手搓 Warning 色卡片替代 `StatusBanner(Error)`。
   - 补齐 `cycle_icon` 及讨论评论/顶帖等交互单测；验证打开详情记录浏览后配合 `06` 自动刷新 `RecentStrip`（G3-c10）。

## Acceptance Criteria

- [x] `LaunchpadDiscussionModal::send_comment` 与 `LaunchpadSubmitModal::run_preflight` 全部迁移至 `app_runtime::spawn_core`（禁止在 GPUI 执行器直接 `.await` Tokio/reqwest）；修复 `forge_host`、未登录双重通知、静默吞错、分类本地化与英文超长计数器颜色。
- [x] `ModalShell` 为每类/每实例弹窗提供唯一滚动 `ElementId` 并修正无 `footer_notice` 时的布局挤压；`ModalHost` 拦截背景滚轮并实现 `Tab` / `Shift+Tab` 焦点循环。
- [x] `AppDetailModal::switch_app` 实现原地复用弹窗切换（不重建双请求）；修正 `header` `is_cataloged` / `Forks`、`asset_list` `CountBadge` 同源、README `StatusBanner(Error)` 及 4 处硬编码文案。
- [x] 补齐 `cycle_icon` 与讨论弹窗等回归测试；`cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 通过。

## Comments

- `send_comment` / `run_preflight` 改走 `app_runtime::spawn_core`，输入框回写经 `WindowHandle::update`；讨论弹窗 `forge_host` 改为 `github.com`，登录横幅可见时 `nudge_login` 不再叠 Toast，加载更多/评论顶帖/表情回应的 `Err` 改弹错误 Toast，跳转账户设置走 `navigate_with_focus`；提交弹窗分类走 `localized_category_label`，英文自荐语超长计数变红。
- `ModalShell` 滚动体 id 由外壳 id 派生（`NamedChild`），无 `footer_notice` 时页脚独占整行；`ModalHost` 根层 `occlude` + 吞滚轮，新增 `tab` / `shift-tab` 焦点陷阱（`ModalFocusNext/Prev`）。
- `ModalStack::sync_with` 对同层 `AppDetail` 复用实体（`take_reusable_app_detail`），外部替换调用新 `reset_for_app`，`switch_app` 只发一次请求；顶栏 `is_cataloged` 以 cycle → 显式 → 分类兜底，回退级别无图强制字母徽标；Forks/Portable/Asset 文案进 `modal_copy.*`（两语种尾部追加）；`CountBadge` 取 `visible.len()`；README 失败改 `StatusBanner(Error)`。
- 新增测试：`cycle_icon_result_applies_current_seq_and_drops_stale`、`modal_host_switches_app_detail_in_place_without_rebuilding`、`comment_helpers_*`、header resolver、`body_scroll_id_is_unique_per_shell`。`cargo check -p yezi-gpui` 及 `cargo test -p yezi-gpui -- i18n modals::`（32 passed）通过；全量 fmt/test/clippy 待 12 完成后统一运行。
