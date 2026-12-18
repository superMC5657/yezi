# Issue 01 · 统一双壳门面、Linux deb 刷新与 Tauri 阻塞调用隔离

Status: resolved
Blocked by: none

[S01 · 共享门面与事件恢复](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [03](03-dual-shell-architecture-guards.md)、[05](../../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[07](../../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[25](../../07-shared-capabilities/issues/25-stable-self-update.md)（S07）、[38](../../12-assets-and-caches/issues/38-tauri-yezi-asset-protocol-and-csp.md)（S12）。

## 目标与复现输入

当前 Tauri `apps/tauri/src-tauri/src/commands.rs` 中约 125 个命令绝大部分绕过 `CoreRuntime` 门面直接调用 `yezi_core::services::*(&rt.state, ...)`，已经引发两类真实双壳漂移：
1. `InstallerFacade::get_installed_apps`（`facades.rs:342-352`）在 Linux 下会刷新 `deb_pending_intents()`，而 Tauri `commands::get_installed_apps`（`commands.rs:894-897`）直接调 `services::get_installed_apps`，静默跳过 `refresh_deb`；
2. GPUI 在 `spawn_core_with` 统一注入 `core.scope(fut)`，而 Tauri 需每个命令手动包裹，导致 `catalog_draft::move_in_to_draft` 与 `IconsFacade` 等链路丢失实例级 `RuntimeSignals::scope`。

## 生产入口

- `crates/yezi-core/src/services/{facades.rs:1-1164,installer_query.rs:79-110,catalog_draft.rs:55}`
- `crates/yezi-core/src/runtime.rs:558-660`
- `apps/tauri/src-tauri/src/commands.rs:1-1478`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 将 Linux `deb_pending_intents()` 检查与 `installer::startup::refresh_deb` 从 `InstallerFacade::get_installed_apps` 下沉至 `services::installer_query::get_installed_apps`（同步核对 `installed_inventory_json` 与 `updates_check::check_for_updates` 入口）。
2. 在 `CoreRuntime` 各门面（`facades.rs`）中补齐 `commands.rs` 当前直接调 `services::*` 但门面尚未暴露的全部方法，并为所有触发网络/图标/OAuth/广场/趋势/更新的异步门面方法统一包裹 `self.state.scope(async move { ... }).await`。
3. 将 `apps/tauri/src-tauri/src/commands.rs` 全部命令切换为调用 `rt.<facade>().<method>(...)`，移除命令层散落的手动 `rt.state.scope(...)` 样板，将 `uninstall_history_page`、`preview_single_file` 纳入第 5 项的统一隔离规则。
4. 对遗留的同步命令采用 `async fn` 和后台隔离。严禁更改任何 Tauri 命令名、camelCase 请求键或响应/事件字段名。
5. 在同一次命令迁移中审计全部 `#[tauri::command]`，包括缓存、`show_file_in_folder`、`open_folder`。门面已异步时直接 `await`，同步 DB/文件工作通过现有阻塞池隔离，优先把双端共有的阻塞段封装在 Core。避免异步函数体内直接抢锁和重复包裹。纯内存读取可同步。检查 `window_size.rs` 的加载与退出写入。
6. 补齐 `NetworkFacade::list_host_quotas`、设置读取、窗口尺寸计算输入与保存。一次替换 GPUI `window.rs:43,82`、`theme/mod.rs:133`、`stores/app_store/startup.rs:113` 的四处直锁，覆盖跨行调用。窗口计算用已读配置，保存使用有序写入，退出等待最后一笔。12 统一首帧配置的传递。
7. 调整受影响的两壳调用点与测试夹具，保持每次提交可编译。保留当前数据库实现，后续替换只发生在 Core 内部。

## 实施验收清单

- [x] `InstallerFacade::get_installed_apps` 与 Tauri `commands::get_installed_apps` 走同一 `installer_query::get_installed_apps` 路径，Linux pending deb intent 刷新逻辑不再仅存于 `facades.rs`。
- [x] `apps/tauri/src-tauri/src/commands.rs` 零直接调用 `yezi_core::services::*(&rt.state, ...)`，100% 通过 `rt.<facade>()` 派发。
- [x] 新增回归测试证明 `IconsFacade` 与 `CustomAppsFacade::move_in_to_draft` 在未额外外包 `state.scope(...)` 时也能把 401/配额信号路由到本实例 `RuntimeSignals`。
- [x] `cargo test --locked -p yezi-tauri`、`cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri test` 全绿。
- [x] Tauri 用慢库、慢磁盘桩验证设置、历史、预览和打开目录不会阻塞 UI，错误映射不变。GPUI 启动配额、主题、窗口尺寸及退出保存通过读写失败和重启测试。
- [x] 对照命令注册表核对 IPC 参数、返回值和 Demo，GPUI 生产代码无 `.state.db()`。

## 边界与交付

统一入口并隔离阻塞操作，修复 `refresh_deb`/`scope` 分叉。保留现有 `Database` 锁模型与前端 IPC 契约。

## Comments

- Linux 云端工作树，修改前 HEAD `78bd06c8`。逐个提取 Tauri 命令签名（去除注入的 `Rt`），对照 `generate_handler!` 注册项：前后均 128 个，命令名、参数名/类型、返回类型、camelCase 注解无差异。带状态的 service 直调 109 → 0；命令手动 scope 3 → 0；同步命令 55 → 10（剩下的是内存读取、纯计算与内存取消）。
- Linux deb 盘点在共享查询的盘点互斥锁内先经阻塞池检查 pending 并按需刷新。JSON 导出和需盘点的更新检查复用该入口；已盘点更新不二扫。命令同步 DB、目录和预览操作移至阻塞池，图标编码仍在阻塞池。趋势充实保留任意自定义 board 字符串，未收窄成枚举。
- Core 异步门面统一路由实例信号；两壳的配额、主题、窗口配置不再自行加 DB 锁。窗口尺寸用已读输入计算；两壳仅在关闭时排队写入，单实例 FIFO，退出显式等待最后一笔及其结果。GPUI 首帧配置的整体卸载仍由 12 负责。
- 定向前端 `vitest run --maxWorkers 1 src/services/api/ipcArgsNaming.test.ts src/demo/lifecycle.test.ts`：2 文件、19/19 通过。已增加双实例模拟 401/配额路由、窗口重启/故障、Tauri 受控阻塞池下五个命令让出调度线程且错误不变的 Rust 用例。Rust 定向命令启动后云执行器重建，不能视为通过；待 Core、两壳及总门禁结果后复核。此处无原生平台或 GUI 延迟实测，也未将静态数量当作耗时收益。

- GPUI 首轮全量的原二进制在默认 Tokio 线程栈下 SIGABRT；按原三项 skip 串行定位，单独执行 `stores::tests::download_and_install_commands_keep_cancellation_and_tamper_separate` 同样稳定溢出。旧 debug 二进制反汇编中，下载门面 poll 的栈帧为 168,024 B，新增的重复 scope poll 栈帧另占 143,992 B；这是帧布局而非峰值用量。安装/下载服务保留唯一的实例信号 scope，在传输边界堆上固定大 Future；保留原回归并加两类门面 Future 大小门禁，不增栈、不新增 skip。
- 默认栈 Core 旧测试二进制单独执行 `facade_reports_cancel_or_idle_timeout_while_headers_are_pending` 同样 SIGABRT。修复后云端 `cargo test --locked -p yezi-core --lib --no-fail-fast`：208 通过、0 失败、11 原有忽略、0 过滤；包含原慢响应回归、两类门面 Future 大小门禁、双实例信号隔离、窗口读写故障及重启。Tauri 受控阻塞池验证 1/1 通过；全量与宿主包管理器环境分开记录。
- 独立冻结源码（基线 `5c5af0f3`，测试树 `7657aec235e37fa3270ddbd8eaa961453d87b7df`）Core 库再次通过 208 个、11 原有忽略；默认栈单独重跑先前溢出的慢响应测试 1/1 通过。GPUI 所有剩余 `.state.db()` 出现均为测试夹具。
- 第一轮冻结 GPUI 的原下载/安装精确回归已通过（默认栈 1/1）；完整并发及串行全量进一步暴露真实草稿移入路径溢出。独立执行 `move_in_keeps_confirmed_aliases_on_failure_and_replaces_them_on_refresh` 稳定 SIGABRT。旧草稿门面 poll 与辅助层 poll 分别预留 238,776 B、211,496 B，根因是内联缓存/网络 Future 反复穿过作用域。在 Core 详情请求边界固定大 Future，取消详情门面重复 scope，并对已测的大网络 Future 在进作用域前固定。新回归覆盖下载、安装、草稿和详情门面。下载门面原、新 poll 帧 168,024 → 2,440 B；安装门面 63,832 → 4,408 B，非累计峰值。
- 第一轮冻结 Tauri 的真实 IPC 用可写临时 HOME 重跑后，宿主仍拒绝无法核实包管理器归属的档案（1 通过、1 拒绝；宿主 dpkg 数据库缺失）。四个原生 Rust/Tauri mock harness 在私有真实 dpkg 命名空间均成功，10 通过、0 失败、0 跳过。未跑真实 WebView、宿主授权、Windows 或 macOS。
- 二次冻结测试树 `1470a4ffeaa1f4de8ce308fe9574e22af7c995d9` 同时包含 02 设置页接入修复。在默认栈分别精确运行两个原溢出用例，均 1/1 通过。GPUI 全量 451 通过、0 失败、3 原有忽略、仅按云端规则过滤 3 项 Unix socket（33.82 秒）；窗口恢复/关闭持久化、主题持久化以及两组实际命令重回归均通过。新反汇编扫描 71 个 GPUI 已链接门面或辅助层 poll 符号，最大显式栈帧 20,480 B；草稿门面 238,776 → 13,608 B，其内部辅助层 211,496 → 11,336 B。这里记录单函数帧布局，不等同于整条调用链峰值。

- 同一二次冻结测试树：Core 库 208 通过、0 失败、11 原有忽略、0 过滤。Tauri 默认特性以私有真实 dpkg namespace 做 Cargo runner 执行 `cargo test --locked -p yezi-tauri -- --test-threads=1`：库 7、阻塞验证 1、实际 IPC 2，共 10/10，0 跳过，主程序与 Rustdoc 门禁无用例且通过。每个容器均验证一个包所有路径和一个不受包管理的路径；不把宿主缺失/不可信数据库的拒绝记作通过。Tauri 前端 172 文件、1866/1866，类型、生产构建、Demo 构建均通过。工作区没有定义 `test` 脚本，本轮以实际 Vitest 全量替代执行计划中的 `pnpm --dir apps/tauri test`。
- 独立将 01 纯差异应用到已提交前置 `7da5e47e`（不含 02）；`cargo test --locked -p yezi-core --lib facade_tests` 6/6 通过，证明可单独入库。独立双壳证据仍是上述冻结集成树；不声明已覆盖真实 WebView 绘制、系统 GUI 延迟、Windows/macOS 或最终工作区回归。

- 03 的全命令审计定位到日志桥两处遗漏：`zlog_get_dir` 在同步处理期间创建目录，`zlog_export_bundle` 在进入阻塞池前创建目录。两处现均在阻塞池执行；目录查询仍尽力创建并返回配置路径，导出仍先检查目录，再由原生保存框选取目标，取消返回 `null`，目录错误按原样拒绝，ZIP 仍由 Core 打包。两个 IPC 名称、零参数和响应类型不变。
- 以受测 38 的冻结基线 `b56995f810` 做同目录红绿对照（两个原文件与 `06c364e7` 的 Git blob 一致）。旧生产代码上，单 worker 饱和时两个生产命令首轮 poll 各独立失败（退出 101，`command ran synchronously`），而真实 Mock IPC 的路径/错误回归 1/1 通过。测试对旧同步查询仅套一层 async，以便首轮 poll 调用原函数；两轮仅清理 `yezi-tauri` 包，并核对重新编译的可执行文件及 SHA-256。
- 同一控制基线修复后，Linux 默认特性的 `cargo test --locked -p yezi-tauri -- --test-threads=1` 在私有真实 dpkg 命名空间全绿：21 通过（库 15、阻塞与 IPC 合同 4、安装 IPC 2），0 失败、0 忽略、0 过滤，Rustdoc 门禁、`cargo fmt --all -- --check` 和 `cargo clippy --locked -p yezi-tauri --all-targets -- -D warnings` 均通过。新增覆盖包括正常创建、被普通文件阻挡时的原始 IO 错误、取消与真 ZIP（包含日志和说明，不包含业务文件）；成功保存用注入的选择路径替代原生对话框，未运行真实 WebView 或系统保存框、Windows/macOS 原生测试，也未测量 UI 延迟。
- 实现与关联验证提交：`7551b2b2`、`0e8e5e55`。
