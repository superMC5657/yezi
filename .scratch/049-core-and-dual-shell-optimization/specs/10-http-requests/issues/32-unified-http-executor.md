# Issue 32 · 统一 `HttpExecutor`（D7 重试、全程超时、Body 上限与限额/401）

Status: resolved
Blocked by: 31

[S10 · HTTP 连接池、重试与请求合并](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [31](31-http-client-registry-and-proxy-herd.md)。直接后续为 [33](33-generic-singleflight-adoption.md)、[45](../../13-installer-reliability/issues/45-structured-net-and-app-errors.md)（S13）。

## 目标与复现输入

1. `forge/http.rs:223-230` 传输失败重探代理后无条件将 `active` 替换为 `new_api_client(...)`，丢弃调用方原本的池种类与重定向策略；
2. 至少 6 处代码用 `.unwrap_or_else(|_| reqwest::Client::new())` 绕过 `proxy::fallback_client()`，意外恢复 reqwest 默认系统代理；
3. `github/http.rs:135`、`forge/{github,gitlab,gitea}.rs`、`discussions.rs:337`、`oauth/*`、`icons/probe.rs:297`、`icons/service.rs:106`、`readme_fetch.rs:494,524` 直接执行无界 `resp.text()`/`resp.json()`/`resp.bytes()`；且 `icons/probe.rs:434-471,658-670` 与 `trends/http.rs:146,334-351` 仅对 `.send()` 加了 `tokio::time::timeout`，流式 body 读取完全脱离超时控制；
4. `forge/http.rs` 的 `Retry-After` 仅支持秒数而不支持 RFC 2822 日期（`trends/http.rs` 另写了一套重复解析）。

## 生产入口

- `crates/yezi-net/src/executor.rs`（新增）
- `crates/yezi-net/src/forge/http.rs:188-260`
- `crates/yezi-catalog/src/{github/{http.rs,readme_fetch.rs,asset_fetch.rs,detail_fetch/{mod.rs,checksum.rs}},icons/{probe.rs,fetch.rs,cache.rs,service.rs},trends/http.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/executor.rs` 实现统一 `HttpExecutor`：
   - 统一请求规格 `HttpRequestSpec { pool: PoolKind, bypass_host, total_timeout, max_body_bytes, retry_policy: D7Policy, observe_host_quota: Option<String>, check_401_ctx: Option<String> }`；
   - **全程超时**：`tokio::time::timeout(total_timeout, async { send + bounded_read_body })`，同时保护建连、响应头与完整流式 body 读取；
   - **强制响应体上限**：所有非大文件安装包的文本/JSON/图片探测/树目录响应强制走有界流读取（超限返回明确截断或超限错误，消除 OOM 风险）；
   - **统一 `Retry-After`**：合并秒数与 RFC 2822 HTTP 日期解析（夹紧上限），删除 `trends/http.rs` 重复实现；
   - **原池重建**：传输失败代理变化时按原 `spec.pool` + `spec.bypass_host` 从 `HttpClientRegistry` 重取客户端；
   - **统一副作用**：按配置自动触发 `note_transport_error`、`notify_rate_limit` 与 `check_auth_expired`。
2. 迁移 `github/http.rs`、`readme_fetch.rs`、`checksum.rs`、`icons/probe.rs`、`icons/cache.rs`、`asset_fetch.rs`、`trends/http.rs` 走 `HttpExecutor`，并彻底删除全仓所有 `.unwrap_or_else(|_| reqwest::Client::new())` / `.unwrap_or_default()` 客户端兜底，统一走 `proxy::fallback_client()`。

## 实施验收清单

- [x] 全仓生产代码零裸 `reqwest::Client::new()` 兜底。
- [x] 本地慢响应/超大响应 HTTP 桩单测验证：慢流式 body 在 `total_timeout` 准时中止；超 `max_body_bytes` 响应在流式阶段即被截断/拒绝，不耗尽内存。
- [x] 代理热变化重试单测验证：以 `PoolKind::IconCdn` 发起请求重探代理后仍重建 `IconCdn` 池（不切到 `Api` 池、不泄漏 Token）。
- [x] `Retry-After` 秒数与 RFC 2822 日期单测全绿。
- [x] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib` 全绿。

## 边界与交付

大文件安装包流式下载仍保留无整包总超时 + 分片空闲超时 + 协同取消（ADR-0004 / 044 契约），仅复用 `HttpClientRegistry` 而不受 `HttpExecutor` 短总超时限制。

## Comments

- 改前基线 `1095f2c3`（Dot 云 Linux、真实 reqwest、HTTP/1.1 回环）：复现仅对 `send` 给 80 ms 预算而随后无界读 body 的旧调用形态。服务立即发响应头，延迟 250 ms 才写主体；三轮均等待到接受完整 4096 B，慢流与第二个同轮请求共耗 258–279 ms。另一个无 Content-Length 响应，预期限制 64 KiB，但旧无界读三轮均接收完整 1 MiB。
- 改后同一回环、相同响应：80 ms 总预算在 81、83、82 ms 中断慢流；三轮均在无 Content-Length 的流式读取阶段拒绝超 64 KiB（明确 TooLarge），不等 EOF；附加回归覆盖可控截断、原 IconCdn 池和同一 host 豁免、授权/Cookie/URL userinfo 不发出及两种 Retry-After 格式。
- 新 executor 统一流式读取（连接、Header、Body 与 D7 重试共用总预算；429 保留调用方限额策略）。大文件下载、分片空闲超时和协同取消由原安装器保持。最终 `cargo test --locked -p yezi-net --lib` 137/137（无失败或忽略，含新增 Latin-1 与 UTF-16 BOM 兼容测试）；最终 `cargo test --locked -p yezi-catalog --lib` 462/462（无失败或忽略），涵盖清单镜像、趋势直连回退、图标、Readme、OAuth 等。最早排队的 Catalog 命令持有字符集依赖更新前的清单，已用最终版本实际重新执行通过。仅计 Dot 云 Linux；无公网服务或原生 Windows/macOS 验证声明。
- 实现与关联验证提交：`ec01f3a8`。
