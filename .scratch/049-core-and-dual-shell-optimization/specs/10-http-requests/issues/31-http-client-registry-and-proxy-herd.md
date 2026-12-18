# Issue 31 · 实例级 `HttpClientRegistry` 与系统代理探测防惊群

Status: resolved
Blocked by: 06

[S10 · HTTP 连接池、重试与请求合并](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [06](../../02-shell-correctness/issues/06-timeout-config-semantics-fix.md)（S02）。直接后续为 [32](32-unified-http-executor.md)、[35](../../11-runtime-lifecycle/issues/35-runtime-isolation.md)（S11）。

## 目标与复现输入

1. 全仓存在 6 套重复的 `reqwest::Client::builder()`（`downloader_http.rs` 自建 `LruPool`、`self_update/verify.rs`、`trends/http.rs`、`forge/http.rs`、`mirror.rs`、`proxy/mod.rs`）和 7 个单槽 `ClientSlot`；
2. `proxy/mod.rs:495-526` 的 `ClientSlot` 仅 1 槽且把 `timeout_secs` 编入缓存键，交替超时或镜像 host 即驱逐整池，且持 `std::sync::Mutex` 初始化 TLS；
3. `proxy/mod.rs:355-403` 冷缓存在调用线程同步探测（Linux 串行 fork 8 次 `gsettings`），每 5s 起裸 `std::thread`，且 `refresh_after_transport_error()` 无防重入，并发断网触发 N 倍惊群。

## 生产入口

- `crates/yezi-net/src/client_registry.rs`（新增）
- `crates/yezi-net/src/{proxy/mod.rs:290-530,forge/http.rs:50-100,305-375,mirror.rs:225-240}`
- `crates/yezi-catalog/src/trends/http.rs:50-85`
- `crates/yezi-desktop/src/{installer/downloader_http.rs:285-380,self_update/verify.rs:265-285}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/client_registry.rs` 实现实例级 `HttpClientRegistry`：
   - 定义 `PoolKind { Api, IconCdn, Manifest, TrendDirect, Download, SelfUpdate, Ping }`，严格遵循 ADR-0012 D5 物理隔离（非 `Api` 池绝不携带认证 Token）；
   - 缓存键为 `(PoolKind, proxy_sig, Option<bypass_host>)`，**彻底移除 `timeout` 作为建池键**（超时由调用方在每次 `RequestBuilder::timeout(...)` 设置）；使用小容量 LRU（如 8 槽）避免多镜像切换抖动；
   - `reqwest::Client` 构建在锁外完成，建好后再插入 LRU 槽（防持锁加载原生证书阻塞并发调用者）。
2. 将 `downloader_http.rs`（删除其重复 `LruPool`）、`self_update/verify.rs`、`trends/http.rs`、`mirror.rs::ping_client`、`forge/http.rs` 全部迁入 `HttpClientRegistry`。
3. 改造 `proxy/mod.rs`：
   - `refresh_after_transport_error()` 增加 `AtomicBool` 防重入与 2s 最小冷却窗口；
   - 后台刷新改用 Tokio `spawn_blocking`（带单飞保护）替换每 5s 裸 `std::thread::spawn`，启动时异步预热快照。

## 实施验收清单

- [x] 全仓生产源码仅 `yezi-net/src/{client_registry.rs,proxy/mod.rs}` 构造 `reqwest::Client::builder()`，删除其余 5 处重复实现与 `downloader_http.rs` 自建 `LruPool`。
- [x] 新增单测：同一 `PoolKind` 交替使用 1.5s 与 12s 超时获取客户端，命中同一池实例不重建。
- [x] 新增防惊群单测：20 路并发调用 `refresh_after_transport_error()` 在冷却窗口内仅触发 1 次底层代理探测。
- [x] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-desktop --lib`、`cargo test --locked -p yezi-catalog --lib -- trends` 全绿。

## 边界与交付

保持 ADR-0025 系统代理动态感知与镜像 host `no_proxy` 豁免语义完全不变。

## Comments

- 改前基线（含 06 的 `461e317c` 后，Linux 本机回环）：同一 HTTP/1.1 keep-alive 服务顺序 GET 6 次，API 超时在 1 s、12 s 间切换，所有响应均读完；三轮 TCP accept 均为 6。隔离子进程清除测试进程的代理 URL，以记录调用次数的 GNOME 模式桩返回 none（无公网请求），冷启动一次 + 并发 20 路传输失败时，每轮各 21 次模式读取。
- 改后同机同桩三轮：6 个 GET 均只用 **1** 个 TCP 连接；模式读取均为 **2**（包含冷启动，20 路错误仅 1 次探测）。注册表按运行时、传输用途和实际代理/豁免签名取池；收录清单不跟随重定向，单独保留 CatalogManifest 安全策略；大文件下载没有整包超时。短期传输失败的等待者共享探测结果，冷启动在快照确认前不会按猜测发送直连请求。
- 定向单测覆盖 1500 ms/12 s 请求覆盖、不同用途/代理/镜像/实例、失败不污染槽位、容量与锁外建池、20 路并发与冷却、作用域恢复。
- Dot 云 Linux 最终回归：`cargo test --locked -p yezi-net --lib`：132 通过；`cargo test --locked -p yezi-desktop --lib`：376 通过、4 个仓库原有 ignored；`cargo test --locked -p yezi-catalog --lib -- trends`：18 通过、438 个按名称过滤。三项均 0 失败，无新增 skip。trends 首次构建碰到并行工单 13 测试夹具字段暂缺；夹具补齐后上述 18 项实际重跑通过。仅 Linux 回环和代理桩，未据此宣称 Windows/macOS 原生验证。
- 实施提交：`1095f2c3`。
