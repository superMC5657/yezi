# 049 / S10 · HTTP 连接池、重试与请求合并

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

同类请求复用连接，传输失败后保留代理、鉴权和超时边界。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [31 · 实例级 `HttpClientRegistry` 与系统代理探测防惊群](issues/31-http-client-registry-and-proxy-herd.md) | [06](../02-shell-correctness/issues/06-timeout-config-semantics-fix.md)（S02） | 049-17 |
| [32 · 统一 `HttpExecutor`（D7 重试、全程超时、Body 上限与限额/401）](issues/32-unified-http-executor.md) | [31](issues/31-http-client-registry-and-proxy-herd.md) | 049-18 |
| [33 · 通用 `Flights<K, V>` Singleflight 全链路接入](issues/33-generic-singleflight-adoption.md) | [24](../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[32](issues/32-unified-http-executor.md) | 049-19 |

## 生产入口

`yezi-net` 的客户端注册、代理、HTTP 执行与共享请求，连接 `yezi-catalog` 的图标和趋势以及桌面下载。

## 实施顺序与边界

1. 31 按用途与代理隔离客户端，复用 06 的请求时限。32 统一重试、响应体限制和限流处理，大文件继续使用空闲超时。
2. 33 在共享请求中隔离账号、资源和强刷策略。按 24 的取消约定，领跑者退出时仍须照顾其他等待者。

## 验收与交接

- **验证方式**　运行本地 HTTP 桩，覆盖代理切换、401、流式慢响应、超大正文、同键并发和领跑者取消。
- **完成条件与交接**　记录连接复用与请求次数，确认凭据不跨池。34 接管任务，41 复用请求合并，45 对照错误语义。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S11 · 任务关停、实例隔离与缓存维护](../11-runtime-lifecycle/spec.md)。
