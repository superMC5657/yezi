# Issue 12 · GPUI 主线程卸载、设置写入顺序与首帧配置复用

Status: ready-for-agent
Blocked by: 01, 02, 03

[S04 · GPUI 主线程与本地库事务](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[03](../../01-core-entry/issues/03-dual-shell-architecture-guards.md)（S01）。直接后续为 [19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[20](../../06-gpui-render/issues/20-gpui-image-decode-bounds-lru-and-tone.md)（S06）、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[34](../../11-runtime-lifecycle/issues/34-task-tracker-and-concurrency-gates.md)（S11）。

## 目标与复现输入

GPUI 前台 UI 线程存在多处同步 SQLite 读写，容易在后台扫描/同步时引起掉帧卡顿：
1. `app_store/events.rs:157-161`：收到 `CoreEvent::UpdateCheckFinished` 时主线程同步调 `get_cached_updates()`。
2. `app_store/settings.rs:18-33`：`save_setting` 在 UI 线程同步执行 `save_setting` + `get_settings` 两次 DB 操作。
3. `app_store/startup.rs:48-74`：`persist_platform_filter` 与 `persist_recent_views_mask` 在每次点击平台筛选芯片或清理最近浏览时同步写 `ui_prefs_set`。
4. 首帧前重复读取配置：`main.rs:195`、`theme/mod.rs:133-143`、`app_store/startup.rs:7` 同步查了 **3 次** `get_settings()`，随后异步快照再查第 4 次。

## 生产入口

- `apps/gpui/src/stores/app_store/events.rs:150-170`
- `apps/gpui/src/stores/app_store/settings.rs:15-65`
- `apps/gpui/src/stores/app_store/startup.rs:1-85`
- `apps/gpui/src/main.rs:185-230`
- `apps/gpui/src/theme/mod.rs:125-160`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. `UpdateCheckFinished` 改为 `spawn_core` 后台拉取 `get_cached_updates()` 后回写 `AppStore`（附世代/序号防乱序覆盖）。
2. `save_setting` 改为乐观更新内存设置并立即驱动本地视图，随后通过 `spawn_core` 异步落盘；落盘失败时回滚至旧值并提示 `settings.persist_failed`（按键串行写入）。
3. `persist_platform_filter` 与 `persist_recent_views_mask` 改为 `spawn_core` 异步写入 `ui_prefs_set`（按键串行落盘，单调序号仅用于保护 UI 回执）。
4. 冷启动收敛：在 `main.rs` 仅读取一次 `HashMap<String, String>`（及最小 UI 偏好），透传给 `Locale`、`YeziTheme`、`WindowOptions` 与 `AppStore`，首帧前只在启动准备阶段读取一次配置。
5. 扫描全部 `apps/gpui/src/{stores,views,modals}/` 的前台调用，特别是 `library.rs`、`install.rs`、`trends/mod.rs`、`starred_feed`、`affinity_privacy.rs`、`storage.rs`。复用 01 门面和 `spawn_core_with`，保护组件存活与请求代际。同步 DB/文件查询在 Core 阻塞池完成，禁止在前台直接等待锁。
6. 复用 01 的窗口门面，启动配置在进入 UI 前准备好，窗口和主题仅消费内存值。按键串行持久化，失败恢复最近成功值，过期失败不能回滚新值。

## 实施验收清单

- [ ] 单测验证 `UpdateCheckFinished` 异步回写更新列表且不阻塞 UI 线程，乱序回执不会以旧覆盖新。
- [ ] 单测验证 `save_setting` 乐观生效、后台持久化成功与失败回滚（恢复旧值并弹出失败 Toast）两条路径。
- [ ] 单测验证快速连点平台筛选芯片时 `ui_prefs_set` 异步执行且最终落盘为最后一次选择。
- [ ] 启动路径核查首帧前仅执行 1 次 `get_settings`；`cargo test --locked -p yezi-gpui` 全绿，并用 `YEZI_FRAME_TRACE=1` 记录冷启动对比。
- [ ] 模拟慢读、组件销毁、快速连写和最后一次写入失败，验证 UI 心跳、内存和重启后的落盘结果。架构守卫与 GPUI 全量测试通过。

## 边界与交付

首帧只读必要配置，22 负责异步启动聚合。

## Comments
