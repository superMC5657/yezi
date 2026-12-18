# 049 / S13 · 安装恢复、扫描与错误分类

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

安装切换失败后仍能确认可用版本，异常路径与错误类别在两壳保持一致。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [42 · 安装目录切换、持久提交与崩溃恢复](issues/42-installer-recovery.md) | [13](../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[14](../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04） | 049-23 |
| [43 · 安装与卸载路径同步 proof/SHA-256 哈希全量卸载至 `run_blocking`](issues/43-installer-async-blocking-offload.md) | [42](issues/42-installer-recovery.md) | 049-24 |
| [44 · `yezi-scanner` 共享 `ScanContext`、批处理 `rpm -qf` 与防 symlink 越界](issues/44-scanner-context-rpm-batch-and-safety.md) | 无 | 049-25 |
| [45 · 结构化 `NetError` / `AppError` 消除 `String` 错误与中文文案匹配](issues/45-structured-net-and-app-errors.md) | [32](../10-http-requests/issues/32-unified-http-executor.md)（S10）、[41](../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12） | 049-27 |

## 生产入口

`yezi-desktop/src/installer/`、`yezi-scanner/src/`、`yezi-core` 安装集成测试与 `yezi-net`、`yezi-db` 的错误定义。

## 实施顺序与边界

1. 42 先验证切换目录、持久化和重启恢复，再由 43 将同步校验移出异步工作线程。保留 047、048 的授权与证明约束。
2. 44 独立核实扫描范围与批量归属。45 按类型处理错误，保留现有前端显示文本。真实操作与隔离夹具分开记录。

## 验收与交接

- **验证方式**　运行安装 E2E、扫描器、网络与数据库测试，注入修订冲突、回滚失败、符号链接越界、认证失效与限流。本规格结束后运行[全量检查](../../executor.md#test-commands)。
- **完成条件与交接**　核对旧版本、备份和用户文件，记录平台缺项。保留最终主线全量检查的提交与命令，供 S14 对照。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S14 · 按实测启用的核心重构](../14-conditional-rollout/spec.md)。
