# 049 / S02 · 交互对齐、短超时与启动维护

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

空筛选、卸载审阅和投稿时间行为一致，短探测不会拖慢启动。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [04 · 修复 Tauri 空平台筛选穿透与生产 IPC dev 守卫](issues/04-platform-filter-and-ipc-guards.md) | 无 | 050-02 |
| [05 · 对齐 GPUI 卸载审阅/历史交互与广场预览时间戳](issues/05-gpui-uninstall-and-launchpad-parity.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01） | 050-03 |
| [06 · 修复 `api_timeout_or` 覆盖短超时并接入 `connect_timeout`](issues/06-timeout-config-semantics-fix.md) | 无 | 049-05 |
| [07 · 冷启动维护任务异步延迟化](issues/07-deferred-startup-maintenance.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01） | 049-06 |

## 生产入口

`platformFilter.ts`、`services/api/client.ts`、两壳卸载界面、`yezi-net/src/config/`、`yezi-catalog/src/icons/probe.rs` 与 `CoreRuntime::bootstrap`。

## 实施顺序与边界

1. 04 和 05 用相同输入对照双壳，覆盖平台信息未加载、备份与重扫并存、整页末尾和失败反馈。
2. 06 区分默认请求时限、短探测上限和建连时限。07 将清理移出首帧，只保留一个可取消的维护入口。

## 验收与交接

- **验证方式**　运行 Web 筛选与 IPC 测试、GPUI 弹窗与历史测试、网络配置和启动测试。用可控时钟核对取消与延迟。
- **完成条件与交接**　提交交互正反例和启动时序。31 沿用 06 的超时语义，34 与 37 接管同一维护任务。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S03 · 旧库迁移、查询与推荐](../03-sqlite-queries/spec.md)。
