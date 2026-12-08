# Issue 10: Management — `SettingsView` Anchoring, Updater Progress, OAuth & `FeedbackState`

Status: resolved
Batch: Batch 5 (Management Views)
Severity: Critical (S-15, S-20, S-22, G4-a5, G4-c8, G4-c9, G4-c10, G4-c11)
Exclusive Files:
- `crates/yezi-gpui/src/views/settings/mod.rs`
- `crates/yezi-gpui/src/views/settings/appearance.rs`
- `crates/yezi-gpui/src/views/settings/updates_rules.rs`
- `crates/yezi-gpui/src/views/settings/storage.rs`
- `crates/yezi-gpui/src/views/settings/network_account.rs`
- `crates/yezi-gpui/src/views/settings/oauth_account_card.rs`
- `crates/yezi-gpui/src/views/settings/affinity_privacy.rs`
- `crates/yezi-gpui/src/views/settings/data_backup.rs`
- `crates/yezi-gpui/src/views/settings/client_update_row.rs`

## Findings

1. **[CRITICAL] 设置页深链锚点滚动（`#settings-account`、`#settings-affinity`）完全失效**（G4-c8）
   - `views/settings/mod.rs:143-188` 在 `render` 内写 `scroll_offset` 永不被 `views/view_shell.rs` 消费，且未清页内搜索词、在 `render` 中直接 mutate store。需基于 `05` 在 `ViewShell` 预留的渲染后锚点消费接口完成精准定位。
2. **[CRITICAL] `ClientUpdateRow` 下载进度回调为空 `|_| {}`，进度永远停在 `0%`**（G4-c9, G4-a5, S-20）
   - `views/settings/client_update_row.rs:57, 191-193, 205, 302-305, 391-471`：进度回调为空、无取消按钮（`cancel_tx` 死字段）、失败文案错用 `check_failed`、安装交接直接 `std::process::exit(0)`、`UpToDate` 永久展示 `InlineNotice(Success)`。
3. **`OAuthAccountCard` 与 `NetworkAccountSection` 缺陷**（G4-a5, G4-c10）
   - `oauth_account_card.rs:134-331, 350`：`slow_down` 退避在下次轮询被丢弃、忽略 `expires_in`、登录/登出未发 `AppEvent::OAuthChanged` 且登录成功缺 Toast、仅展示 `github.com` 配额。
   - `network_account.rs:260-266, 488-545`：手动 `sync_catalog(true)` 未发 `CatalogSynced`/`CustomAppsChanged`；清单源配置未入高级折叠区且缺「重置默认」与取消按钮。
4. **`UpdatesRules` 与 `AffinityPrivacy` 规格缺口与 `StatusTag` 违规**（S-15, G4-a5, G4-c10）
   - `updates_rules.rs:149-154, 242-253`：缺 `UpdateFrequency::Daily`；规则管理按钮缺 `<CountBadge>`。
   - `affinity_privacy.rs:212-247, 372`：6 个信号计数违规套用 `StatusTag`（应遵循 `docs/count-display.md`）；13 项隐私看板字段漏渲染 7 项（`viewed_count`, `search_query_count`, `interest_seeds`, `feedback_count`, `top_categories`, `top_languages`, `last_synced_at`）；画像同步/清空反馈未发 `AffinityUpdated`。
   - `StorageSection` / `NetworkAccountSection` / `AffinityPrivacySection` 未响应 `DataImported` / `AffinityUpdated`。
5. **设置页 `Success`/`Info` 行内反馈未用 `FeedbackState` 自动消失 & 静默吞错**（S-20, S-22, G4-c11）
   - 设置页 4 处未自动消失：`settings/network_account.rs`、`settings/affinity_privacy.rs`、`settings/data_backup.rs`、`settings/client_update_row.rs`（`pending/*` 两处由 `09` 独占收口）。
   - 吞错与忙态：`appearance.rs:53-59`、`updates_rules.rs:53`、`storage.rs:83`（及 `open_dir`）、`network_account.rs:183, 435, 526`、`affinity_privacy.rs:102` 均 `let _ = save_setting(...)` 吞错；`data_backup.rs:404-498` 按钮忙态未禁用。

## Acceptance Criteria

- [x] 修复设置页深链锚点滚动：清空页内搜索筛选、避免在 `render()` 内 mutate 状态，通过视图生命周期/滚动句柄确保 `#settings-*` 精准定位。
- [x] `ClientUpdateRow` 接入真实下载进度流与取消按钮、修正错误文案与退出/重启交接逻辑、`UpToDate` 不永久挂 `InlineNotice(Success)`。
- [x] 修复 `OAuthAccountCard` `slow_down`/`expires_in`/`OAuthChanged`/Toast 及多托管源配额；补齐 `sync_catalog` 事件、清单高级折叠/重置/取消、`UpdateFrequency::Daily`、规则 `<CountBadge>`、13 项隐私字段与合法计数样式、事件联动。
- [x] 全设置页接入 `FeedbackState` 自动消失，消除全部 `save_setting`/`open_dir` 静默吞错并在 `DataBackupSection` 忙态禁用按钮。
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 实现：深链焦点改在 store `observe_in` 回调中消费（`render` 不再改写 store，删除硬编码 `save_scroll_offset`），消费时清空页内搜索与 `InputState`、高亮目标，再调用 05 预留的 `ViewShell::scroll_to_anchor_after_render`；锚点坐标由 `#settings-account` 账号卡片与 `#settings-affinity` 区块的 `on_children_prepainted` 实测窗口坐标提供（每次请求前清空，未就绪时由 ViewShell 重试）。
- `ClientUpdateRow`：下载进度经 `watch` 通道实时回传百分比；下载中显示取消按钮，经 `cancel_tx` 通知 core 中止，`Cancelled` 回落「有可用更新」并提示；失败按阶段区分 `check_failed`/`download_failed`/`relaunch_failed`；安装器接管与重启改为 `cx.quit()` 正常退出；已是最新/有更新/已就绪改用 `FeedbackState` 自动消失，常驻提示只留下载中/手动安装/失败。
- `OAuthAccountCard`：`slow_down` 写回状态机间隔并沿用到后续轮询，按 `expires_in` 计算截止时刻、到期提示超时；登录成功发 `OAuthChanged` + 成功 Toast，退出发 `OAuthChanged`；配额按宿主排序列出全部托管源。`NetworkAccountSection`：手动同步发 `CatalogSynced` 与 `CustomAppsChanged`；清单源输入收入「高级设置」折叠区，补「恢复官方源」与二次确认「取消」；`DataImported` 时回显镜像/清单源。
- `UpdatesRules` 补 `UpdateFrequency::Daily`，规则按钮挂 `<CountBadge>`（hideZero）；`AffinityPrivacy` 计数改为「标签 + `<CountBadge>`」并补齐 13 项字段（9 个计数 + 偏好分类/语言/兴趣方向 + 最近同步时间），信号源切换/同步/清空后发 `AffinityUpdated`；`Storage`/`AffinityPrivacy`/`NetworkAccount` 订阅 `DataImported`/`AffinityUpdated` 刷新。
- 网络/画像/备份/存储/客户端更新行内 `Success`/`Info` 全部改为 `FeedbackState` 自动消失；所有 `save_setting` 结果均分支处理（失败就地报错并中止后续动作，如保存清单源失败不再同步），`open_dir` 失败行内报错；`DataBackupSection` 忙态禁用 4 个操作按钮。
- 本地化：`settings`/`client_update`/`affinity_privacy` 段尾追加文案。实测：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test -p yezi-gpui` 192 项通过（首轮 `stores::tests::app_store_handles_all_10_core_events_and_8_app_events` 出现一次 `condition timed out` 计时偶发失败，该测试未改动，单跑与随后连续 3 轮全量均通过）。
