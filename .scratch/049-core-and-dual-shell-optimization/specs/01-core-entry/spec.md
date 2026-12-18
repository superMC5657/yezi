# 049 / S01 · 共享门面与事件恢复

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

双壳通过同一入口读取安装状态，事件滞后后能恢复最新会话与更新列表。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [01 · 统一双壳门面、Linux deb 刷新与 Tauri 阻塞调用隔离](issues/01-facade-and-tauri-io.md) | 无 | 049-01、050-04、050-13、049-14 |
| [02 · 共享事件恢复、Tauri 全量替换与 OAuth 去重](issues/02-event-stream-and-resync.md) | 无 | 049-02、050-01 |
| [03 · 双壳门面、事件流与阻塞调用守卫](issues/03-dual-shell-architecture-guards.md) | [01](issues/01-facade-and-tauri-io.md)、[02](issues/02-event-stream-and-resync.md) | 049-03、050-04、050-13 |

## 生产入口

Tauri 的 `commands.rs`、`event_bridge.rs` 和 GPUI 的 `app_runtime.rs`、`window.rs` 经 `yezi-core` 的 `services/facades.rs`、`runtime.rs` 访问服务与事件。

## 实施顺序与边界

1. 01 在迁移 Tauri 命令时就隔离同步工作，先补齐窗口、主题和配额门面。保留当前数据库实现。
2. 02 将重订阅、游标与补发放在 Core。两壳区分读取失败、真实空值和迟到快照。03 用正反例固定这两条调用路径。

## 验收与交接

- **验证方式**　运行 `architecture_guards`、Core 事件测试、两壳与前端订阅测试，模拟小容量通道、慢库、登出和重新登录。
- **完成条件与交接**　两壳均能补发遗漏信号，过期结果不覆盖新状态。12 复用这些门面，22 与 36 复用快照字段语义。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S02 · 交互对齐、短超时与启动维护](../02-shell-correctness/spec.md)。
