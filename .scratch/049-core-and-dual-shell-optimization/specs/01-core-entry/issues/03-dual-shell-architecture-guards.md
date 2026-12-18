# Issue 03 · 双壳门面、事件流与阻塞调用守卫

Status: ready-for-agent
Blocked by: 01, 02

[S01 · 共享门面与事件恢复](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](01-facade-and-tauri-io.md)、[02](02-event-stream-and-resync.md)。直接后续为 [12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）。

## 目标与复现输入

此前 `architecture_guards.rs` 仅守卫了 crate 依赖闭包与 Tauri 文件树白名单，未守卫 `commands.rs` 是否绕过门面以及 GPUI 是否使用 `subscribe_with_marks`，导致 `refresh_deb` 与滞后丢信号漂移悄然发生。

## 生产入口

- `crates/yezi-core/tests/architecture_guards.rs:473-530`
- `apps/tauri/src-tauri/src/commands.rs`
- `apps/gpui/src/app_runtime.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-core/tests/architecture_guards.rs` 新增 `tauri_commands_route_exclusively_through_core_facades`：
   - 扫描 `apps/tauri/src-tauri/src/commands.rs`，断言不出现 `services::` 函数调用、不出现 `&rt.state` / `rt.state.` 直接访问（仅允许 `rt.<facade>()`、`rt.paths`、`rt.channel` 等公开 `CoreRuntime` 门面接口，DTO/错误类型导入例外）。
2. 新增 `shells_use_core_event_stream_for_primary_event_bridge`：
   - 断言 `apps/tauri/src-tauri/src/event_bridge.rs` 与 `apps/gpui/src/app_runtime.rs` 生产代码（不含 `#[cfg(test)]` 段）通过 `CoreEventStream` 订阅，禁止直接调用裸 `.events.subscribe()`。
3. 补充守卫自身正反例单元测试（如字符串扫描 helper 测试）防止误报或漏报。
4. 扫描两壳生产代码，覆盖跨行、空白和测试模块嵌套。禁止直接 `.state.db()`、命令同步触碰 DB/FS/OS 以及直接调用阻塞数据库入口。检查 Tauri 窗口适配和 GPUI 主题、窗口、启动路径。允许门面内后台隔离与纯内存查询。

## 实施验收清单

- [ ] `tauri_commands_route_exclusively_through_core_facades` 在当前代码通过，且构造绕过调用的字符串样本能稳定触发断言失败。
- [ ] `shells_use_core_event_stream_for_primary_event_bridge` 在当前代码通过，且能拦截裸 `.events.subscribe()`。
- [ ] `cargo test --locked -p yezi-core --test architecture_guards`、`cargo clippy --locked --workspace --all-targets -- -D warnings` 全绿。
- [ ] 加入跨行直锁、伪装同步命令、合法 DTO 引用与测试夹具的正反例。守卫不要求特定数据库类型。

## 边界与交付

仅新增静态架构守卫测试，不改生产运行时行为。

## Comments
