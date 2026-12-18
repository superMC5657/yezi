# Issue 22 · 启动快照和平台批量回填一次接通双壳

Status: ready-for-agent
Blocked by: 02, 12, 14, 15, 19

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）。直接后续为 [23](23-tauri-backup-drafts-and-preferences.md)、[24](24-gpui-cancellation-and-cache.md)、[36](../../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。

## 目标与复现输入

双端分散加载启动状态，平台缺失时为同一批应用逐条发起请求。把读取、去重、补写与失效策略集中在 Core。

## 生产入口

`crates/yezi-core/src/{runtime.rs,services/facades.rs,services/catalog_detail.rs}`、`apps/gpui/src/stores/app_store/{startup.rs,platform.rs}`、`apps/tauri/src/app/hooks/{useAppSubscriptions.ts,usePlatformBackfill.ts}`、Tauri 命令、注册表和 Demo。

## 实施范围

1. 新增异步 `startup_snapshot`。一次读作用域获取设置、收藏、关注及通知、更新规则、自定义应用、缓存更新和 OAuth 用户，合入下载、当前配额、启动目录同步标记。复用 02 的空值/失败语义和 12 首帧配置，已有设置快照且修订号未变时不再查设置表。目录、已安装、最近浏览的独立加载不丢失，不持锁等待网络。启动标记成功交付后才消费。
2. `get_platforms_lite_batch` 规范化 ID、去重、过滤空项、最多五路并发，按输入关联结果与逐项错误。复用 14 的统一回填写入。复用已有富卡命中，通知搜索与富卡视图失效，41 接管持久缓存。一次 IPC 不代表一次网络请求。
3. 同一工单接通 GPUI、Tauri `get_startup_snapshot` / `get_platforms_lite_batch` 和 Demo，删除逐项启动与分批循环，保留单项兼容接口。应用结果前校验账号、请求代际和本地修改序号。

## 实施验收清单

- [ ] Core 对照逐项查询验证字段与部分失败。双壳在快照延迟期间完成登出、下载、修改设置，迟到结果不覆盖新状态。
- [ ] 20 个缺失项只发一次批量 IPC，检查并发、重复、缓存命中、部分失败及空批次。两壳重试仅拉缺失项。
- [ ] `cargo test --locked -p yezi-core --lib`、两壳测试、Web check 与 Demo 构建通过，记录首帧前配置读取与 IPC 次数。

## 边界与交付

不得串行等待全量网络结果后才开窗。

## Comments
