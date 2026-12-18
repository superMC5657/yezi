# Issue 12 · GPUI 主线程卸载、设置写入顺序与首帧配置复用

Status: resolved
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

- [x] 单测验证 `UpdateCheckFinished` 异步回写更新列表且不阻塞 UI 线程，乱序回执不会以旧覆盖新。
- [x] 单测验证 `save_setting` 乐观生效、后台持久化成功与失败回滚（恢复旧值并弹出失败 Toast）两条路径。
- [x] 单测验证快速连点平台筛选芯片时 `ui_prefs_set` 异步执行且最终落盘为最后一次选择。
- [x] 启动路径核查首帧前仅执行 1 次 `get_settings`；`cargo test --locked -p yezi-gpui` 全绿，并用 `YEZI_FRAME_TRACE=1` 记录冷启动对比。
- [x] 模拟慢读、组件销毁、快速连写和最后一次写入失败，验证 UI 心跳、内存和重启后的落盘结果。架构守卫与 GPUI 全量测试通过。

## 边界与交付

首帧只读必要配置，22 负责异步启动聚合。

## Comments

- 基线 `079162ea`。GPUI 在创建 App 前由 Core 一次准备设置映射、窗口尺寸和需要的 UI 偏好，语言、主题、窗口和 AppStore 共用；异步首屏快照不再重复读设置。03 对主题和窗口的两条过渡例外已删除，守卫改为拒绝旧调用点。新旧源只差 12 与测量入口对生产启动 API 的适配，未夹入 25。
- 设置和 UI 偏好由按键有序的 Core 阻塞池任务保存，不跟着设置页销毁而取消。普通设置立即显示；回执以实际成功值为准，最新失败回滚并提示，迟到结果不覆盖新输入。目录源仍在真实落盘后才启动同步，失败保留草稿。更新完成异步读取缓存，并按变化序号拒绝迟到结果；同步盘点与取消纳管并发时，在移除提交后重新取库存。补齐相关的镜像、偏好、扫描目录、规则和系统目录操作卸载。
- Linux 纯候选 `cargo test --locked -p yezi-gpui`：458 通过，0 失败，3 原有忽略，仅云端规则过滤 3 项 Unix socket；`cargo test --locked -p yezi-core --test architecture_guards` 24/24；`cargo fmt --all -- --check` 通过。真实 SQLite 阻塞与触发器测试覆盖更新完成心跳、迟到缓存回执、设置立即生效、失败 Toast、快速连写、实体销毁后仍保存、失败筛选回滚；真实 GPUI 测试窗口两次调整大小后走关闭钩子，排空并重开 SQLite 读到最新有效普通窗口尺寸。
- 同一实际 SQLite trace 与 GPUI 主窗画布探针，`YEZI_FRAME_TRACE=1` 在 TestAppContext 前初始化。16 对普通配置 + 3 对旧平台偏好，平衡交换试验顺序，38 次都是实际自动 CPU paint，不强制 draw。排除 Core 引导和共同测试夹具阶段，首画前启动线程 SQL 为：完整设置映射 2→1、普通点读 5→0、目录源点读 2→0、偏好点读 3→0（改为单次偏好批量）。新的 2 条查询均在构造 App 前，构造 App 到首画启动线程 0 条 SQL；worker 的重复设置映射 1→0，旧偏好迁移写从 UI 转移到 worker。
- 同一普通物理 SQLite 夹具在故意占用连接时，旧设置派发等待看门狗解锁（1506.28 ms），心跳同样在解锁后；新派发为 1.99 ms，独立心跳在解锁前，最终从新打开的 SQLite 读到已保存值。不将人为等待当作自然磁盘耗时。普通离屏首画最近秩 p50/p95 为 304.32/1003.92 → 282.35/980.47 ms（完整 16 对 10 对更快）；排除共同的离线夹具布置后，p50 为 42.14 → 46.79 ms（8/16 对更快），云端波动较大，不宣称稳定首帧耗时提升。证据仅是 Linux 新进程、真实 SQLite、GPUI 测试平台和 CPU 画布，不代表清空系统页缓存后的启动、原生窗口/GPU 呈现、Windows 或 macOS。
- 实现与关联验证提交：`0e62299c`、`b5321817`。
- 第 19 项复核了 12 之后的分支：末尾冗余 return 与设置回执类型触发严格 Clippy，`2248d222` 单独修正；保留原始红测，精确修正树格式及 GPUI 全目标严格 Clippy 均通过。
