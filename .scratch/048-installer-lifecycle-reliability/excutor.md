# 048 · 安装、更新与恢复执行计划

**执行本文件即执行整个 048。** 首次从 [S01 的工单 01](specs/01-deb-install/issues/01-deb-integration.md) 开始，按下表连续推进至 S10。中断后按[续做与提交](#run)恢复。每阶段完成验证、记录和提交后直接进入下一阶段，无需逐阶段确认。用户明确指定局部范围时，只执行指定部分。

[共同约束](#contract) · [控件改动边界](#ui) · [验证命令](#test-commands) · [原生验收矩阵](specs/10-native/spec.md) · [验收与结束条件](#release)

用户从 Release 选择适合当前设备和安装实例的构建。下载可取消，校验异常的文件不能继续使用。安装或更新后，两壳应能说明系统实际发生了什么、记录是否保存成功，以及用户可以继续做什么。重启、外部更新或失败恢复后仍能找到正确的程序，原有配置和其他应用不受影响。

## 执行顺序

工单在 048 内按执行顺序统一编号，分规格内不重新起号。每份分规格列出本阶段工单与直接前置。工单文件中的 `Status`、`Blocked by`、验收清单和 `## Comments` 是进度依据。`Blocked by` 列的是全局工单号，`none` 表示没有直接前置。

| 顺序与分规格 | 工单 | 交付结果 |
|---|---|---|
| [S01 · deb 选包、封存与系统授权](specs/01-deb-install/spec.md) | 01–05 | 能选对包、阻止降级并安全交给系统安装 |
| [S02 · deb 入口、安装记账与失败恢复](specs/02-deb-recovery/spec.md) | 06–09 | 能找对入口并恢复已解包或未记账的安装 |
| [S03 · deb 版本、外部盘点与 Orca 身份](specs/03-deb-inventory/spec.md) | 10–12 | 外部变化、版本和 Orca 身份得到核实 |
| [S04 · 下载取消、超时与完整性终态](specs/04-downloads/spec.md) | 13–15 | 取消、等待和完整性终态一致 |
| [S05 · 跨平台选包、仅下载与安装结果](specs/05-selection-results/spec.md) | 16–18 | 首选构建、仅下载与实际部署结果一致 |
| [S06 · Linux AppImage、便携版与 RPM](specs/06-linux-formats/spec.md) | 19–23 | 验证外部归属、运行环境与 RPM 生命周期 |
| [S07 · Windows 安装器与便携版](specs/07-windows/spec.md) | 24–26 | 核实系统安装范围、便携布局及恢复 |
| [S08 · macOS 应用包、PKG 与独立程序](specs/08-macos/spec.md) | 27–31 | 核实应用包身份、归档、PKG 与独立程序 |
| [S09 · 双壳反馈、错误分类与可访问性](specs/09-feedback/spec.md) | 32–34 | 核对现有界面上的反馈、取消类别与语言 |
| [S10 · 分平台原生验收](specs/10-native/spec.md) | 35–38 | 依次核实 deb、Windows、macOS、其他 Linux 格式 |

<a id="run"></a>

## 续做与提交

1. **定位进度。** 核对分支、HEAD 和用户已有修改。首次从 01 开始。续做时先检查上次记录的提交和证据，从编号最小、尚未完成且前置均已 `resolved` 的工单继续。仅展开当前规格、对应工单和需要核实的前置证据。
2. **实施与验证。** 01–34 从生产入口复现，先保留失败用例，再修复并跑定向测试。已有行为满足要求时补齐必要覆盖。仅替代必须隔离的系统交接点，交付原生复测样例和步骤。系统授权、真实发行包、系统重启等由 35–38 验收。实施单中的重启恢复指重开进程和数据库。
3. **记录与提交。** 逐项勾选有证据的条目，在 `## Comments` 追加受测版本、环境、命令、结果、替代点和缺项。每个分规格通过定向测试后单独提交该阶段变更，勿夹带用户的其他修改。随后在工单记录实现提交 SHA，随下一阶段或最终文档提交保存。全部验收项通过才改为 `Status: resolved`。
4. **处理阻塞。** 先尝试在范围内解决。仍受环境、授权或前置限制时，保留原状态与未通过条目，记录已完成部分、缺少条件及复测方法。继续其他独立工单，条件恢复后按编号补做。可提前准备样例和构建。01–12 通过后可先执行 35 的 [deb 专项](specs/10-native/spec.md#deb)，不得提前关闭 35。
5. **复验或重开。** 共用逻辑改变时按影响复测前序用例。若已有结论失效，撤销受影响的勾选，将实施单恢复为 `ready-for-agent`、原生单恢复为 `ready-for-human`，在原记录后追加原因和受影响提交。沿直接后续逐项检查，重开证据失效的下游工单。保留历史结果，复验通过后再关闭。
6. **原生验收。** S09 后对候选运行工作区检查。S10 逐张处理 35–38，先完成可自动执行的准备与构建。人工操作由测试人员在获准的可丢弃环境完成。按[原生复测规则](specs/10-native/spec.md#retest)核对候选提交和产物，缺少某平台时继续其余平台。

整个计划按一次任务执行，避免拆成独立的 `/implement-spec` 调用。遵守 [AGENTS.md](../../AGENTS.md) 的提交及停止规则，不自动启动代码审查、合并、推送或发布。

<a id="contract"></a>

## 共同约束

- **共享核心优先。** `yezi-model` 放跨平台类型，`yezi-assets` 负责兼容性，`yezi-scanner` 提供入口证据，`yezi-net` 负责网络与事件，`yezi-catalog` 负责详情及缓存分类。`yezi-db` 持久化实例与证据，`yezi-desktop/src/installer/` 负责生命周期。两壳仅通过 `yezi-core::services` 或 `InstallerFacade` 接入。两端不得单独判断默认资产、所有权或取消类型。
- **保留普通用户的正常路径。** 沿用现有安装、校验、备份和预览机制。只在真实歧义、产品身份变化或授权范围扩大时核对。更新绑定不授予移除权。保留外部路径、用户命名、配置和邻居文件。禁止静默跨产品替换、全系统依赖修复或附带清理。
- **核对真实结果。** 文件传输、完整性、安装效果、待重启和持久化分别判定。按实例和世代复核写入，长时间进程、授权与网络请求期间释放数据库写事务。涉及数据库变更时查 [S02 的记账与恢复规则](specs/02-deb-recovery/spec.md#reconciliation)。
- **隔离系统操作。** 开发机仅做隔离验证。真实提权、安装和卸载只在获准的可丢弃环境完成。凭据仅由用户在系统授权界面输入。S10 中 `ready-for-human` 的四张工单也逐张处理，先完成可自动验证的准备、构建和取证。未实际执行的交互、重启和原生行为明确标为待验收，不能用模拟结果代替。

### 生产入口

- Tauri 从 `apps/tauri/src/app/hooks/useInstallState.ts` 和 `useDownloadTasks.ts` 经 `services/api/installer.ts`、`apps/tauri/src-tauri/src/commands.rs` 到共享服务。进度回程包含 `event_bridge.rs`。
- GPUI 从 `apps/gpui/src/stores/app_store/install/queue.rs` 和 `install.rs` 经 `CoreRuntime::installer()`、`InstallerFacade` 到同一服务，进度回程包含 `download_store.rs`。测试 recorder 提前返回的路径只证明派发。
- 核心经 `services/installer_install.rs`、`installer_download.rs`、`installer_uninstall.rs` 调用共享安装器，同时检查 `services/scanner.rs`、`updates_check.rs` 和运行时快照。主责工单通过现有接口接通两个壳，遵守下方的控件改动边界。若缺少必要接口，先在 Core 提供结构化动作和结果。
- Tauri 请求参数 camelCase，Rust 参数及响应和事件字段 snake_case。演示数据只接受约定请求键。默认采用已验证的 Tauri 语义。采用 GPUI 更完整的迟到结果处理时，以两壳同一组正反例证明无损。

<a id="ui"></a>

### 现有控件的改动边界

允许调整现有桥接、事件绑定、状态、文案、本地化资源和可访问性属性，包括键盘操作、焦点返回、可读名称及现有的复制操作。保持页面结构、布局、样式和弹窗层级不变。

05 的可用动作、07 的重新检查、08 的入口选择和 34 的完整诊断应先核实现有控件能否承载。若必须增加控件、交互入口或布局，在原工单记录复现路径、缺失能力和最小改动建议，保留对应验收项供人工决策。其余独立工作继续。

<a id="test-commands"></a>

## 测试与回归

先读仓库 `AGENTS.md`、`CONTEXT.md`、ADR-0004、0035、0037、0039 和 `docs/guides/uninstall.md`。按需查 044、045、047 的对应规格。以实际调用链为准，行号只定位审查基线。

每次修复保留正常路径、原失败场景和延迟回执的证据。使用临时 SQLite、本地 HTTP、真实文件和事件，只替代必须隔离的系统交接点。验证 Tauri 命令序列化、客户端及组件和 GPUI 的真实队列、回调及事件泵。同一组乱序、重试、并发、批量、遮挡和语言切换场景应得到一致的动作与结果。

### 验证命令

在隔离副本和独立配置中运行。各阶段按改动选用定向测试。S09 后、S10 结束前对最终候选运行工作区检查，核对两壳和演示构建。Rust 包版本及平台依赖以实际提交为准。

```bash
cargo test --locked -p yezi-desktop --lib -- installer::deb installer::platform installer::downloader
cargo test --locked -p yezi-assets --lib
cargo test --locked -p yezi-catalog --lib
cargo test --locked -p yezi-scanner --lib
cargo test --locked -p yezi-db --lib
cargo test --locked -p yezi-desktop --lib -- installer::
cargo test --locked -p yezi-core --lib -- installer_e2e_tests
cargo test --locked -p yezi-core --test architecture_guards
cargo test --locked -p xtask
cargo test --locked -p yezi-gpui
cargo test --locked -p yezi-tauri
pnpm check
pnpm build
pnpm build:demo
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast
git diff --check
```

另外检查 `.github/workflows/ci.yml`、`.github/scripts/check-rust.sh` 的真实平台作业。分别在 002/022 子进程运行权限、AppImage、Bundle、终端及 deb 定向测试。扫描样例应避开会被过滤的临时目录，并控制 PATH 中同名宿主程序。原生专用测试缺少目标工具时报告缺项，不能以通过总数掩盖跳过。

<a id="release"></a>

## 验收与结束条件

- **实施完成**要求 01–34 各自的隔离回归、双壳边界测试和样例交接通过，并完成[工作区检查](#test-commands)。目标平台专属的编译和自动化用例须在相应环境验证。缺少环境时标明缺项。
- **deb 专项**允许 01–12 通过后优先执行 [D1–D7](specs/10-native/spec.md#deb-tests)。可单独报告该轮结果。deb 里程碑完成还要求 35 的全部前置满足、最终候选的共用检查和受影响场景复测通过。其他平台的原生验收独立进行。
- **原生验收**由 35–38 分别记录真实发行包、系统交互、授权、系统重启和实际运行结果。各单均需通过 [C1–C6](specs/10-native/spec.md#common-tests) 和[对应格式验收](specs/10-native/spec.md#format-tests)。隔离回归与模拟结果不能代替原生证据。
- **048 完成**要求 38 张工单全部通过，证据适用于最终候选。所有 P1、目标平台构建和双壳回归通过后再评估合并。原生验收未完成时不宣称具备正式发布条件。

到达 S10 后复查全部工单，有可继续的工作就补齐并复验。全部完成或只剩当前确实无法执行的事项时，按上述标准一次性汇报。

- 分别统计实施工单通过数（共 34 张）和原生验收通过数（共 4 张），单列 deb 专项与最终候选结论。
- 按 S01–S10 列出测试、提交、未通过的工单编号、剩余条件和复测入口。标明仅编译、模拟和未执行的范围。

## 审查追踪

25 个审查问题各有一张主责工单。01、04 提供配套验证，17、18、22、23、25、26、31 为兼容性专项，35–38 为原生验收。P2-09 同时需要 14 的网络和 04 的系统进程证据。

审查范围为 `6efc90f0e765b4be3c94bb81632b63bc1f949264..74d569ed15a8fa3781b426047dd6c8067f7c30d3`。本计划中的 P1、P2、P3 编号只指本轮审查，与 047 的同号问题无关。
