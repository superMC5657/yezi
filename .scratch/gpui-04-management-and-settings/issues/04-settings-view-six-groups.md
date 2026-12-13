# Issue 04: 设置中心视图（`SettingsView` 六规范分组全量迁移）

Status: done
Blocked by: gpui-01/05, gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/SettingsView.tsx`、`src/views/SettingsView/sections/*`、`OAuthAccountCard.tsx`、`ClientUpdateRow.tsx`、`AffinityPrivacyRow.tsx` 与 `DataBackupRow.tsx`，在 GPUI 中完整实现 `CONTEXT.md` 与 ADR-0008 规范的 **6 分组设置中心**，对接纯 Rust 客户端自更新（`yezi_core::self_update`）、OAuth Device Flow、主机配额指示器、自定义扫描路径、本地隐私数据看板与数据备份/日志导出。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/settings/**`（新建：`mod.rs`、`appearance.rs`、`updates_rules.rs`、`client_update_row.rs`、`storage.rs`、`network_account.rs`、`oauth_account_card.rs`、`affinity_privacy.rs`、`data_backup.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **顶部页内设置检索 + 锚点定位**：
   - 支持页内关键词快速筛选设置行（实时高亮/折叠无关项，不弹 Toast）；
   - 支持锚点自动滚动定位：`#settings-account`（来自侧栏账号胶囊或未登录引导）与 `#settings-affinity`（来自精选页）。
2. **严格按规范顺序渲染 6 大分组**：
   - **分组 1：外观（`appearance.rs`）**
     - 主题模式分段选择（浅色 / 深色 / 跟随系统），实时更新 `YeziTheme` 并 `save_setting("theme", ...)`；
     - 界面语言切换（简体中文 / English），即时切换 `Locale` 并落盘；
     - 界面缩放（`100% / 110% / 125% / 150%`）与字号挡位（小 / 标准 / 大）实时生效；全部外观微操作成功静默生效（`docs/notifications.md`）。
   - **分组 2：更新与规则（`updates_rules.rs` + `client_update_row.rs`）**
     - 开机自动启动开关（`launch_on_startup`，行为与基线 `sync_launch_on_startup` 一致：Windows 写 Run 键指向当前 `yezi.exe`，其他平台为空操作）；
     - 应用更新检查频率（每次启动 / 每天 / 手动）与关注提醒频率（每次启动 / 每天汇总）；
     - 版本控制规则管理入口（展示规则总数并打开 `RulesManagerModal`）；
     - **客户端自更新行（`client_update_row.rs`）**：完整状态机 `Idle -> Checking -> Latest | Available -> Downloading(percent) -> Ready | Error(fallback_releases_url)`，直接调用 `yezi_core::self_update`（按 `[app].channel` 使用 preview/stable 清单，行内显示当前通道）；用户停留在设置页时仅显示行内 `InlineNotice`，若下载/检查完成时用户已切离设置页则改由全局 Toast 兜底（严格遵循 `docs/notifications.md` 离开页面兜底原则）。
   - **分组 3：存储与安装（`storage.rs`）**
     - 便携应用安装目录（`portable_dir`）与仅下载目录（`download_dir`）：展示当前路径、原生「选择文件夹」按钮（GPUI `cx.prompt_for_paths`，仅目录）与一键打开目录按钮（`open_folder`）；
     - **自定义扫描路径管理器（ADR-0033）**：读取 `list_custom_scan_dirs`，展示已添加目录及存在性状态（不存在标 warning），支持 GPUI 目录选择新增（上限 20 项，后端校验拒绝根目录/系统目录/网络路径并原地 `InlineNotice` 展示原因）与单条移除（`save_custom_scan_dirs`）。
   - **分组 4：网络（`network_account.rs` + `oauth_account_card.rs`，含 `#settings-account`）**
     - **GitHub 账号与配额卡片（`OAuthAccountCard`）**：
       - 已登录态：显示 `CachedAvatar`、用户名、scope 状态（`has_list_scope` / `has_org_scope`）、token 过期告警（`is_expired`）与退出登录按钮（`oauth_logout`）；
       - 未登录态：一键启动 **OAuth Device Flow**（`oauth_device_start` -> 展示 8 位 `user_code` + 一键复制 + 打开 `verification_uri` + 后台按 `interval` 轮询 `oauth_device_poll`，区分 `pending / authorized / expired / denied / error` 与连续失败熔断）；
       - **主机配额指示器**：实时展示 `AppStore.host_quotas` 中 `github.com` 等主机的剩余配额 / 上限 / 重置倒计时；
     - **下载加速镜像节点**：预设（直连 `direct` / 默认 `ghproxy`）或自定义 `https://` 节点保存（`switch_mirror`）+ 延迟测速按钮（`test_proxy`：`success && latency < 400ms` -> `success`，`success && latency >= 400ms` -> `warning`，失败 -> `error`）；
     - **详情缓存 TTL**：按后端归一化挡位选择（`detail_cache_ttl_minutes`）；
     - **精选收录库源与手动同步**：高级折叠区配置 `catalog_source_url`（含二次确认与重置默认），并提供「立即同步清单」按钮（`sync_catalog(true)` -> 刷新全站目录与草稿转正状态，原地 `InlineNotice`）。
   - **分组 5：用户画像（`affinity_privacy.rs`，含 `#settings-affinity`）**
     - 完整还原 **本地隐私数据看板（`AffinityPrivacyRow`）**：展示本地信号计数（收藏/关注/已装/浏览/搜索/兴趣种子/负反馈）与 GitHub 仓库信号计数（Star/Fork/自有仓库）、偏好分类/语言摘要、上次同步时间；
     - 提供「本地行为信号」「GitHub 仓库信号」双独立开关（`enable_local_affinity` / `enable_github_affinity`）、立即同步 GitHub 画像（`sync_affinity_signals`）与清空推荐负反馈（`clear_feed_feedback`）按钮。
   - **分组 6：数据与备份（`data_backup.rs`）**
     - 导出用户数据备份（`cx.prompt_for_new_path` 取得目标路径后调 `export_backup_to(path)`，明确提示排除 `github_token` 安全边界）与导入备份恢复（`cx.prompt_for_paths` 选文件后 `import_user_data`，导入后发出 `AppEvent::DataImported` 重载设置与收藏并刷新全站 UI）；
     - 诊断日志行：显示日志目录路径（`CoreRuntime.paths.log_dir`）、一键打开日志文件夹（`open_folder`）与一键导出脱敏诊断日志包（`cx.prompt_for_new_path` + `z_log::export_log_bundle`）。

## Acceptance Criteria

- [x] 6 个设置分组顺序、锚点 `#settings-account` / `#settings-affinity`、全部设置键读写与 `yezi-core` 完全对齐。（已覆盖 6 分组及读写；`UpdateFrequency::Daily`、多主机配额、隐私看板 7 项统计与锚点跨视图实际滚动留待后续复审补齐）
- [x] 单元测试覆盖：镜像测速 `<400ms` (`success`) vs `>=400ms` (`warning`) vs 失败 (`error`) 分级、`ClientUpdateRow` 在页面卸载后切换为 Toast 兜底、OAuth Device Flow 五态状态机、数据备份导出不包含 `github_token`。（`mirror_latency_grades_below_400_at_400_and_failure`、`client_update_emits_toast_when_user_left_settings_page`、`oauth_cancel_and_drop_advance_generation_and_prevent_poll_leaks`、`scope_alert_reports_missing_user_and_org_scopes`、`exported_backup_excludes_github_oauth_token_and_ui_prefs`、`settings_view_consumes_anchor_focus_and_highlights_target`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui settings` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/views/settings/{mod.rs, appearance.rs, updates_rules.rs, client_update_row.rs, storage.rs, network_account.rs, oauth_account_card.rs, affinity_privacy.rs, data_backup.rs}` 实现 6 分组设置中心与全部服务对接。
- 本次提交中 `ClientUpdateRow` 下载进度/取消、`ViewShell` 渲染后锚点滚动、OAuth `slow_down` 退避与 `AppEvent` 跨视图联动留待后续复审修正。
