# Issue 06 · 修复 `api_timeout_or` 覆盖短超时并接入 `connect_timeout`

Status: resolved
Blocked by: none

[S02 · 交互对齐、短超时与启动维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [31](../../10-http-requests/issues/31-http-client-registry-and-proxy-herd.md)（S10）。

## 目标与复现输入

1. `crates/yezi-net/src/config/mod.rs:204-211` 的 `api_timeout_or(fallback)` 只要全局 `api_timeout_seconds > 0`（默认 `12`）就返回 12s，覆盖了调用方显式传入的更短超时：`icons/probe.rs:489-491`（期望 `1500ms` SimpleIcons 探测）与 `icons/probe.rs:552`（期望 `5s` 分支探测）默认全等待 12s；
2. `config/yezi.toml:35` 定义了 `connect_timeout_seconds = 15`，但 `forge/http.rs:62,322` 硬编码了 `Duration::from_secs(5)`，`mirror.rs:230` 甚至未设置 `connect_timeout`。

## 生产入口

- `crates/yezi-net/src/config/mod.rs:203-212`
- `crates/yezi-net/src/forge/http.rs:60-66,320-326`
- `crates/yezi-net/src/mirror.rs:229-236`
- `crates/yezi-catalog/src/icons/probe.rs:485-495,548-558`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/config/mod.rs` 新增 `api_timeout_capped(preferred: Duration) -> Duration`：当 `api_timeout_seconds > 0` 时返回 `preferred.min(Duration::from_secs(secs))`，否则返回 `preferred`。
2. 审视全仓所有 `api_timeout_or(...)` 调用点：短超时探测（`simple_icon_timeout`、`resolve_probe_branches` 等）一律改为 `api_timeout_capped(...)`；常规 API 缺省调用保留 `api_timeout_or(...)`。
3. 新增 `connect_timeout() -> Duration`（读取 `network.connect_timeout_seconds`，0 时回退默认 5s 并合理夹紧），替换 `forge/http.rs:62,322` 硬编码与补齐 `mirror.rs:230` 的建连超时。

## 实施验收清单

- [x] 新增单测：在默认 `api_timeout_seconds = 12` 配置下，`api_timeout_capped(Duration::from_millis(1500))` 返回 `1500ms`；当配置为 `1s` 时被夹紧为 `1s`。
- [x] `simple_icon_timeout()` 与 `resolve_probe_branches()` 生效超时不再被 12s 覆盖。
- [x] `forge/http.rs` 与 `mirror.rs` 均使用 `config::connect_timeout()`。
- [x] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib -- icons::probe` 全绿。

## 边界与交付

不更改 `config/yezi.toml` 的字段名与默认值语义，仅修正运行期读取逻辑。

## Comments

- Dot 云端 Debian Linux，工作树基线 `78bd06c8`。改前以 `rg -n 'api_timeout_or|connect_timeout' crates config` 并读取嵌入 TOML 复核：12 s 配置覆盖了单 slug 的 1500 ms 和分支探测的 5 s；Forge 两处固定 5 s，镜像测速未设建连超时。这是配置路径基线，不是网络延迟实测。
- 快路径、README 图标、D8、分支探测取局部时限与配置的较小值；单 slug 的 HEAD/Range/回退和响应体共享时限。常规 Git Trees、趋势详情和按批估算总时限仍用配置缺省。Forge、镜像测速共用建连时限（默认配置 15 s，显式 0 回退 5 s，最大 120 s）。
- 已添加默认/低值/零值、建连上界及本地停滞响应体的回归用例。定向 `git diff --check` 通过。初次执行本票两条 Cargo 命令均返回 127（无 cargo）；Rust 测试未计通过，待工具链就绪后按清单复验。
- 恢复工具链后，rustc 1.100.1，`cargo test --locked -p yezi-net --lib` 131/131；`cargo test --locked -p yezi-catalog --lib` 449/449，其中 `icons::probe` 11/11（含默认时限、停滞 Range 响应体与 404/405 请求回退）。两套均无忽略、无过滤；Rust 格式和本票差异检查通过。

- 独立实施提交：`461e317c`。
