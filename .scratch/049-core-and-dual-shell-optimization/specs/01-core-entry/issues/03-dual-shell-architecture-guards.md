# Issue 03 · 双壳门面、事件流与阻塞调用守卫

Status: resolved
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

- [x] `tauri_commands_route_exclusively_through_core_facades` 在当前代码通过，且构造绕过调用的字符串样本能稳定触发断言失败。
- [x] `shells_use_core_event_stream_for_primary_event_bridge` 在当前代码通过，且能拦截裸 `.events.subscribe()`。
- [x] `cargo test --locked -p yezi-core --test architecture_guards`、`cargo clippy --locked --workspace --all-targets -- -D warnings` 全绿。
- [x] 加入跨行直锁、伪装同步命令、合法 DTO 引用与测试夹具的正反例。守卫不要求特定数据库类型。

## 边界与交付

仅新增静态架构守卫测试，不改生产运行时行为。

## Comments

- 改前：独立 Git tree `63eb9a8391` 的 18 场源文件对照，以实际 `rustc --test` 编译原守卫全文。12 个 03 生产路径突变全部假绿 15/15；清洁/DTO/测试夹具三个正控通过，依赖别名、越白名单文件、model 层 IO 三个旧负控分别准确失败。
- 改后：同 12 个突变全部被拦截、正控不误报、旧负控仍会失败。通过 Rust AST 展开模块入口（尊重 `cfg(test)` 并保留未知平台/特性），按实际命令、事件生产入口、窗口与主题检查；不靠 grep 或只看共享流名称出现。同步隔离必须可在源码中证明：即时求值的参数、在 worker 内只创建未执行的 future、同名本地假包装、以及 join 后新同步 IO 均不视为已移出。合法 DTO 与三个无状态错误投影保持可用。
- 现存边界：GPUI 首帧前语言读取和 Tauri 启动前尺寸读取仍进入同步门面，关窗队列只在退出 flush；GPUI 前台主题与窗口两处同步读为 #12 已知债务，严格绑定原文件/函数/API 各一处，不允许增长，迁移时应同步删除到期例外。未把这些同步读声称为无 I/O。03 的检查发现 Tauri 日志两个既存前台 mkdir；它们由独立 01 修复移入真实阻塞线程，03 无相关豁免，也不改变任何生产运行时路径。
- 独立原版回放：仅套 03，严格报告 Tauri 两处 mkdir（23/24，唯一失败为前台守卫）；叠 01 日志补丁后 24/24。真实 `cargo test --locked --offline -p yezi-core --test architecture_guards` 在 da4f084c + 两份窄补丁的云端 Linux 冻结树中 24/24。
- 最终冻结源：`0e8e5e55` + 纯 03（包含 01 Tauri 日志迁移、38、43 及之前 lint 修正），逐文件 SHA 清单 `e811a807fde7db958040658b939ca5532e0da0576c44f56d95cee00c70a3bb8f`。Dot 云 Linux 的 `cargo test --locked --offline -p yezi-core --test architecture_guards` 24/24、无忽略；`cargo clippy --locked --offline --workspace --all-targets -- -D warnings` 退出 0（2m49s）。首轮 Clippy 因未加载现有 GTK sysroot 未启动完；在同一 SHA 正确加载环境后完整重跑通过。Clippy 编译两个壳层及所有本机 target，不是 Windows/macOS 原生测试。
- 12 移除同步主题/窗口读时，同步删 `GPUI_12_DEBT` 中相应原调用及更新 `shell_guard_bounds_known_gpui_startup_debt_to_one_specific_method_per_site` 的期望。守卫拒绝给相同位置增加第二次调用，也拒绝保留已经不发生的豁免。
- 实现与关联验证提交：`079162ea`。
