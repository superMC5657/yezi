# ui-redesign 低风险修复复核

基线为 `b8c37fa9`。修复提交为 `a59bd36f`。范围取自 `review-v2.md` 的 8 项低风险。该记录与原报告一起保留在本地。

## 复现与回归

| 项目 | 修复前隔离复现 | 修复后检查 | 主要用例 |
|---|---|---|---|
| R11 | 空字符串备份实际应用 0 项，新增的应用数量断言失败。 | 备份改用另一个非空目录，核对应用 1 项、全局目录为新值、旧安装的有效目录仍为原值，并通过单文件绑定预览。另保留直接清空设置的对照。 | `crates/yezi-core/src/installer_e2e_tests.rs` 的 `legacy_shared_imports_remain_single_files_on_settings_and_backup_changes` |
| R25 | 连续选择英文、中文，延迟第一笔成功、第二笔拒绝。选择框恢复英文，实际语言仍为中文。 | 同一设置按顺序保存，只有最新请求应用最终值。失败时回到上一笔成功值，同步断言选项、i18n 和文档语言。 | `apps/tauri/src/useAppSettings.test.tsx` |
| R26 | 从 220 拖至 250 后，迟到的 264 覆盖显示。拖到 250 后按右方向键再松手，保存值仍为 250。 | 已编辑宽度优先。分别验证松手、取消、失去指针捕获、拖回起点、普通单击、键盘微调和重启。 | `apps/tauri/src/components/SidebarResizeHandle.test.tsx` |
| R27 | 分享徽章和合集连续复制，旧结果会清除后一次失败提示。旧请求拒绝还会执行备用复制。登录码重试成功后旧错误仍在。 | 复制成功、失败和重置使用同一个请求状态，过期结果不再触发备用复制。复核分享、合集重建、历史路径、已安装路径和登录会话。 | `apps/tauri/src/components/` 下的 `ShareBadgeModal.test.tsx`、`CollectionShareModal.test.tsx`、`notifications.test.tsx`、`OAuthAccountCard.test.tsx` |
| R28 | Tauri 使用中英文完整标题搜索都找不到入口。GPUI 的分组过滤也遗漏了该标题。 | 两端直接使用当前语言下的 `uninstall_review.history`，覆盖大小写和首尾空格。 | `apps/tauri/src/views/SettingsView.test.tsx`、`apps/gpui/src/views/settings/mod.rs` |
| R29 | 两个页面打开行尾菜单后用上下键，焦点仍在触发按钮。复核又发现鼠标移动后键盘没有从当前项继续。 | 按方向键循环并跳过停用项，指针与键盘使用同一焦点，Esc 归还焦点。复核菜单外输入、选择框及批量更新确认面板。 | `apps/tauri/src/views/InstalledView.test.tsx`、`apps/tauri/src/views/PendingView.test.tsx` |
| R30 | 先写 Unix 无写端 FIFO 及指向 FIFO 的符号链接超时用例。Windows 上用目录替代非普通文件，验证打开前拒绝的断言在旧代码失败。没有在 Windows 上复现 Unix 阻塞。 | 准备配置、写前复核、交换后校验、跨卷复制和运行时加载都检查普通文件，并在 Unix 使用非阻塞打开和句柄复核。保留指向普通文件的符号链接。 | `crates/yezi-net/src/config/template.rs` 的 `startup_skips_unconnected_fifos_including_symlink_targets` 和 `config_snapshot_rejects_non_files_before_opening_them` |
| R36 | 对延迟核实 v1 → v2 的临时数据库注入历史写入中断，旧逻辑丢失待核实记录。同版本重装还可能被归为更新。 | 安装登记与完整回执同事务提交。中断后仍是 v1 且保留待核实记录，移除故障后可离线重试，只留下 1 条完成历史。原始动作在交接前保存，同版本按原始请求区分重装和更新。缺少动作的旧回执沿用版本变化判定。 | `crates/yezi-core/src/installer_e2e_tests.rs` 的 `e2e_external_installer_update_must_change_the_recorded_program`、`crates/yezi-desktop/src/installer/activity.rs` 的 `same_version_recheck_uses_the_original_action_even_for_bound_programs` |

## Standards

按 `AGENTS.md` 和 ADR-0040 复查。菜单的悬停和键盘焦点原先可同时高亮两个项目，已统一。另复核了同版本操作类型和登录码复制的错误状态，均先补失败用例再修正。

## Spec

按原报告复核，发现拖动中使用键盘会丢失最后一次调整，以及同版本原生包重装在延迟核实时会误记为更新。两个边界均已回归通过。R11 只修正测试输入和断言，未改变备份对空值的处理。

## 最终验证与限制

- Windows 本地隔离环境中使用临时目录、临时数据库、模拟安装交接、测试服务和模拟剪贴板。未操作真实用户目录，未运行实际系统安装器。
- Tauri 前端全部 2,254 项通过，TypeScript 类型检查和 Tauri Rust 端 `cargo check --tests` 通过。
- Rust 定向回归 113 项通过，其中 core 21、desktop 15、net 77。GPUI 定向回归 15 项通过。改动的 Rust 文件通过格式检查，提交通过空白检查。
- `yezi-net` 和 `yezi-desktop` 的测试代码通过 x86_64 Linux 目标的 `cargo check --tests`，交叉检查使用 Zig 和本机已有的 OpenSSL 头文件。未链接或运行 Linux 可执行文件，未在 macOS 原生执行。Unix FIFO 用例仍需原生环境实跑。前端测试有 jsdom 未实现 Canvas 和 React act 的非致命提示。界面交互通过 jsdom 与 GPUI 测试框架验证，未操作真实桌面窗口。
