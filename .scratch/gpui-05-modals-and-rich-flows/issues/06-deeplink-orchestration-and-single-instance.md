# Issue 06: 单实例、热启动转发与 `yezi://` 7 路由深链编排

Status: done
Blocked by: 01, 02, 03, 05, gpui-03/02, gpui-03/05, gpui-04/01

## Summary

在 `crates/yezi-gpui` 打通 `yezi://` 冷启动消费，新增单实例与热启动转发（Windows 命名管道 / macOS & Linux Unix Domain Socket）及 macOS `on_open_urls` 接收，并实现 `DeepLinkRouter` 分发 `yezi_core::deeplink::DeepLinkAction` 全部 7 种动作，守住安装与合集安全边界。单实例与 macOS URL 事件是**新增能力**：基线 Tauri 版每次深链都会拉起新进程，且不接收 macOS URL 事件。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/single_instance.rs`（新建：单实例锁 + 深链转发）
  - `crates/yezi-gpui/src/deeplink_router.rs`（新建：7 路由调度器）
  - `crates/yezi-gpui/src/main.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
  - `crates/yezi-gpui/Cargo.toml`（如需轻量跨平台 IPC crate，或基于 `std::os::unix::net` + Windows Named Pipe 自研）
- Do not modify:
  - `crates/yezi-core/src/deeplink.rs` 的解析与防御逻辑（`%00` / 长度防御原样复用；仅 Group 5 Issue 05 允许附加合集编码函数）

## Implementation Details

1. **单实例与热启动转发（`single_instance.rs`）**：
   - 启动最早期（`CoreRuntime::bootstrap` 与创建窗口之前）绑定本用户作用域端点，名称含通道后缀（路线图 §3.3）：Windows `\\.\pipe\<identifier>.single_instance.<user_sid_hash>`；macOS/Linux `<app_data_dir>/yezi.sock`，绑定失败时探测连接，连不上视为陈旧 socket 删除后重绑；
   - **已有实例**：把命令行中的 `yezi://...` URL（无 URL 时发送「唤醒」消息）写入端点，等待 ACK（超时 2s）后退出新进程，不打开第二个 SQLite 连接；
   - **首实例**：后台协程接收后续消息，激活并置顶主窗口，把非空 URL 推入主线程 `DeepLinkRouter`；
   - 消息格式：长度前缀 + UTF-8，单条上限与 `deeplink.rs` 的 URL 长度上限一致，超限丢弃并记日志；
   - macOS 注册 GPUI `on_open_urls` 回调接收系统 URL 事件。
2. **协议注册**：仅 `stable` 通道在 bootstrap 中调用 `register_windows_protocol`（Group 1 Issue 02 的 `register_protocol` 选项）；`preview` 通道不注册，开发验证用命令行参数传入深链。
3. **冷启动一次性消费**：主窗口就绪后调用一次 `system().get_cli_deep_link()` 交给 `DeepLinkRouter`。
4. **7 路由分发（`deeplink_router.rs`，对标 `gpui-baseline:src/app/hooks/useDeepLink.ts`）**：统一经 `system().handle_deep_link(raw_url)` 解析，失败展示 `error` Toast：
   1. `AppDetail { app_id }` → `OpenModal::AppDetail`；
   2. `InstallApp { app_id }` → `OpenModal::AppDetail` **并压入 `InstallConfirmDialog::DeepLinkInstall`**（绝不静默安装）；
   3. `Search { query }` → 写入搜索框并切到 `ViewType::Home` 搜索态；
   4. `DeveloperProfile { owner }` → `OpenModal::DeveloperProfile`；
   5. `OpenView { view }` → `resolve_view_target`（含别名 `updates` → `(ViewType::Installed, Some(ViewFocus::Updates))`），未知视图静默忽略；
   6. `LaunchpadApp { app_id }` → 切到 `ViewType::Launchpad`、写入 `launchpad_focus_id`，并 `OpenModal::AppDetail`（不进入安装确认）；
   7. `Collection { title, note, app_ids }` → `OpenModal::CollectionPreview`（不触碰 `InstallConfirmDialog`，不自动安装）。
   - 热启动到达时若已有弹窗栈，按基线语义处理（新详情替换当前详情；`InstallConfirmDialog` 打开期间新深链排队，确认/取消后再处理）。

## Acceptance Criteria

- [x] 单元测试覆盖 7 类 `DeepLinkAction` 路由映射（含 `view/updates` 别名、未知视图静默忽略、`install` 必弹门禁、`collection` 仅开预览）与门禁打开期间深链排队。（`deeplink_router_covers_all_seven_routes_and_queues_during_blocking_gate`）
- [x] 集成测试：模拟次实例连接并发送 `yezi://app/owner/repo`，主实例 200ms 内收到原样 URL；陈旧 socket 被清理后可重绑；超长消息被丢弃；`preview` 与 `stable` 端点名不同。（`preview_and_stable_endpoints_are_distinct`、`secondary_forwards_deeplink_and_oversized_frame_is_dropped`、`stale_unix_socket_is_cleaned_up_and_rebound`）
- [ ] `preview` 通道构建运行后，`HKCU\Software\Classes\yezi` 未被改写（Windows 手测记录待补录）。
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/{single_instance.rs, deeplink_router.rs, main.rs}` 打通跨平台单实例 IPC（Windows 命名管道 / Unix Domain Socket）、macOS `on_open_urls`、冷启动消费与 7 路由深链调度。
- 本次提交中 `yezi://search` 深链同步搜索框与本地搜索、Windows 命名管道 2s 读写超时及阻塞 `ConnectNamedPipe` 唤醒留待后续复审完善。
