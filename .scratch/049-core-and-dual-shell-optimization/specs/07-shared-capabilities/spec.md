# 049 / S07 · 启动聚合、视图取消与稳定版自更新

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

双壳一次接入启动快照和批量回填，关闭视图不影响其他调用者。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [22 · 启动快照和平台批量回填一次接通双壳](issues/22-startup-and-platform-batch.md) | [02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[12](../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[14](../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）、[15](../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[19](../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06） | 050-13、050-14、050-15 |
| [23 · Tauri 备份、草稿、配额和偏好接入 Core](issues/23-tauri-backup-drafts-and-preferences.md) | [22](issues/22-startup-and-platform-batch.md) | 050-14 |
| [24 · GPUI 视图取消、定点图标更新与缓存上限](issues/24-gpui-cancellation-and-cache.md) | [19](../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[20](../06-gpui-render/issues/20-gpui-image-decode-bounds-lru-and-tone.md)（S06）、[22](issues/22-startup-and-platform-batch.md) | 050-15 |
| [25 · 独立验证 Tauri 稳定通道自更新迁移](issues/25-stable-self-update.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[15](../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05） | 050-14 |

## 生产入口

`CoreRuntime`、`services/facades.rs`、两壳启动与平台回填、`ClientUpdateRow.tsx` 和 `yezi-desktop/src/self_update/`。

## 实施顺序与边界

1. 22 一次接通两个壳和 Demo。23 接入备份、草稿、配额、隐藏和偏好。24 只取消视图拥有的读取，保留业务写入。
2. 25 独立提交并验证 stable 与 preview 清单、签名、取消、重启与失败恢复。平台未验证时保留可用路径，不阻塞 26。

## 验收与交接

- **验证方式**　对照快照与逐项查询、20 个缺失平台的 IPC 次数、共享请求取消及备份恢复。自更新使用隔离夹具并分别记录目标系统证据。
- **完成条件与交接**　逐项交付启动、回填与账号变更用例。33 复用取消契约，36、41 复用启动读口与缓存失效语义。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S08 · 共享资源、领域规则与长列表](../08-shared-models/spec.md)。
