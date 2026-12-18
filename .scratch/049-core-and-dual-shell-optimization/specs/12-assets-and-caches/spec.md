# 049 / S12 · 本地资产协议、色调与分页缓存

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

本地图片按受限路径提供，双壳共享图标色调和按账号隔离的分页缓存。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [38 · 在 `icon_codec.rs` 注册沙箱 `yezi-asset` 协议与 CSP 更新](issues/38-tauri-yezi-asset-protocol-and-csp.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[13](../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04） | 050-19 |
| [39 · 切通前端协议 URL、`IconReady` 直出与移除大块 Base64 堆缓存](issues/39-tauri-web-asset-url-and-icon-ready-direct.md) | [02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[16](../05-tauri-render/issues/16-tauri-icon-store-o1-and-viewport-gate.md)（S05）、[17](../05-tauri-render/issues/17-tauri-markdown-inplace-and-list-hotpaths.md)（S05）、[38](issues/38-tauri-yezi-asset-protocol-and-csp.md) | 050-20 |
| [40 · `IconTone` 下沉 `yezi-assets` 落盘计算并持久化透出双端](issues/40-core-icon-tone-persistence.md) | [08](../03-sqlite-queries/issues/08-schema-v13-migration-and-pragmas.md)（S03）、[13](../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[20](../06-gpui-render/issues/20-gpui-image-decode-bounds-lru-and-tone.md)（S06）、[37](../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）、[39](issues/39-tauri-web-asset-url-and-icon-ready-direct.md) | 050-21 |
| [41 · 三大 L1+L2 缓存（Search / Starred / RepoEnrich）类型化收口至 `yezi-core`](issues/41-core-typed-search-starred-enrich-caches.md) | [22](../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[24](../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[33](../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10）、[35](../11-runtime-lifecycle/issues/35-runtime-isolation.md)（S11）、[39](issues/39-tauri-web-asset-url-and-icon-ready-direct.md) | 050-22 |

## 生产入口

Tauri 的 `icon_codec.rs`、`event_bridge.rs`、`iconStore.ts`，Core 的图标与分页门面，以及 GPUI 图片和搜索状态。

## 实施顺序与边界

1. 38 先验证根目录、MIME、路径与 CSP。39 再切换 Tauri URL 和事件，保留 Demo 输入，禁止本地地址写回远端字段。
2. 40 在锁外计算色调并处理旧库懒回填。41 复用 22 的平台回填和 33 的请求合并，登出后拒绝旧响应回写。

## 验收与交接

- **验证方式**　验证路径越界、同名替换、损坏图、旧库重开、并发回填、账号切换与单次分页水合，比较 IPC 字节及内存。
- **完成条件与交接**　记录三平台协议表现与 Demo 结果。将图标升级和缓存隔离用例交给 46、47 复验。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S13 · 安装恢复、扫描与错误分类](../13-installer-reliability/spec.md)。
