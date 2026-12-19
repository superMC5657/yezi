# Issue 23 · Tauri 备份、草稿、配额和偏好接入 Core

Status: resolved
Blocked by: 22

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [22](22-startup-and-platform-batch.md)。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）、[27](../../08-shared-models/issues/27-shared-domain-models-in-yezi-model.md)（S08）。

## 目标与复现输入

使 Tauri 备份、草稿校验、配额与偏好和 GPUI 使用相同规则。

## 生产入口

`apps/tauri/src/components/{DataBackupRow,OAuthAccountCard}.tsx`、`views/{pending/draftModel.ts,InstalledView.tsx,manage/manageModel.ts}`、`crates/yezi-core/src/services/`、Tauri 命令、注册表和 Demo。

## 实施范围

1. Tauri 通过门面暴露 `export_backup_to` 与 `validate_custom_draft`，复用核心导出与 `draft_field_errors`，移除 TS 拼包和重复校验。文件选择与提示保留在 UI。
2. `list_host_quotas` 用 01 门面，首屏用 22 快照，后续订阅事件显示余量与重置倒计时。已安装页增加「已隐藏」和取消隐藏，沿用 `CountBadge`。
3. 接通 `ui_prefs_get/set`，仅在目标缺失时迁移本地偏好，成功后再标记迁移完成。Demo 不依赖桌面存储。

## 实施验收清单

- [x] 导出只需一次 IPC，验证可恢复、无令牌和私有偏好，取消及写入失败有反馈。双壳对照草稿正反例与迟到响应。
- [x] 测试迁移重复执行、中断重试、已有新值、配额实时刷新、隐藏与恢复。检查 01 守卫、Web check 与双构建。

## 边界与交付

自更新由 25 单独交付。

## Comments

### 单票对照与门禁

- 基线 `28162870`，候选代码与用例树 `76d28fcb2c499901521de4573a68d581f64f5b95`。同一导出测试在基线捕获 4 次读取加 1 次写入（5 次 IPC，最后带 TS 拼装的完整 JSON）；候选只发一次 `export_backup_to({ fileName })`。同一 Core 构建 v1 文件和回执计数，导入仍是单独一次 `import_user_data`。已安装清单和日志的原入口保留。
- 草稿暂存/提交校验都委托 Core；编辑期间限频，动作时重新校验。A 的迟到拒绝或成功不能替换 B 的错误，也不能对 B 发起旧保存。隐藏签只展示隐藏行，沿用 CountBadge 和既有取消隐藏规则，隐藏时不露出更新动作。配额用 22 启动快照并按 host 合并实时事件，迟到快照不回退已更新的 host；每个 host 不另查配额或身份。
- 偏好迁移包含平台、趋势榜、Star 查询目标、最近浏览遮罩与草稿分节。沿用 GPUI 的线格式，SQLite 原子地只插入缺失值，成功持久化的行即完成标记。前端以可控 IPC 回执注入故障，覆盖读失败、写失败、晚到读、有新值、响应丢失后重开、无覆盖竞争及用户连续两写。抽取同源 SQL 在磁盘上两条真实 SQLite 连接中复验：竞争败方写入 0 行，已提交而未回执的值重开可读，第二次迁移不覆盖。
- 云端 Linux：同根 `cargo test --locked --offline -p yezi-core -p yezi-db --lib --no-fail-fast`，Core 223 通过（11 个既有 ignored）、DB 134/134，非缓存命中。旧运行 cwd 在 /tmp 时已有 scanner 用例误落到只读 HOME（222/223），保留该失败；仅把测试进程 cwd 置于可写项目根后重跑全套，无新增跳过。01 架构守卫 24/24。用真实 `28162870` 的 GPUI ELF（附不改变行为的 24 只测探针）复跑原有 6 条：偏好重开、草稿共享错误、隐藏范围、多 host 配额、导出保密和 Tauri 旧文件恢复；该二进制不含 23，非候选 GPUI 全包重编。
- `pnpm check --maxWorkers=1`（TypeScript + 全 Vitest）183 文件、1958/1958，两种生产构建通过。原下载/更新进度回归改为按 Downloads 角色导航（新增 Hidden 改变了旧索引），未放宽原断言。Chromium 156 两种生产资产各一次真实点击验证：用户备份请求 1 次、只带文件名；18/60 → 17/60，无追加配额读；平台迁移后重开不重复写；Alacritty 只在已隐藏显现且恢复只发一次规则调用。稳定包注入仓库自带的模拟 IPC，Demo 用其原适配器；浏览器验证不证明真实文件落盘、系统选择器或原生 WebView。
- 同源 Linux Tauri Rust 全包 29/29，严格 Clippy 通过。测试 ELF `03bc9fcb679fb9e5eb0cc92e2c9573b96f3fb8dc2dbb4a25b746ecbb8d540ef2` 运行新增两例：文件选择结果注入后使用同一生产 worker 真正落盘；Tauri 写出的文件由 GPUI 所用 Core 门面恢复，GPUI 路径写出的文件经 Tauri 注册 IPC 恢复，重开两库复查收藏、关注、设置与草稿。两文件逐字节一致，无凭据或私有偏好；取消不落盘，写入失败不报成功，非法文件名被注册 IPC 拒绝。注册 IPC 另测草稿正反例、偏好缺失写入和原子保留新值、剩余为 0 的配额及保留冻结的隐藏恢复。旧手工归档 IPC 用私有真实 dpkg 归属库，其他用例普通运行，无额外过滤。未运行真实系统对话框或原生 WebView，也未做 Windows/macOS 原生验收。
- 实现与关联验证提交：`3ec96b36`。
