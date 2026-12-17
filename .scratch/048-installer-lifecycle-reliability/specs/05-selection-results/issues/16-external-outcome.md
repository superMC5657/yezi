# Issue 16 · 区分外部安装器退出、实际升级和等待重启

Status: resolved
Blocked by: none

[S05 · 跨平台选包、仅下载与安装结果](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-12**。没有直接前置。直接后续为 [23](../../06-linux-formats/issues/23-rpm-lifecycle.md)、[26](../../07-windows/issues/26-windows-system-install.md)、[30](../../08-macos/issues/30-mac-pkg.md)、[33](../../09-feedback/issues/33-error-summary.md)、[36](../../10-native/issues/36-windows-native.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

原 E2E 的 runner 只返回 Ok，旧文件未变化且静态版本缺失，记录却变成 2.0.0 和 Verified。

## 生产入口

- `installer/{engine.rs:1368,engine.rs:894,engine.rs:1656,platform/mod.rs:40,platform/windows.rs:133}`
- `crates/yezi-core/src/{installer_e2e_tests.rs:1681,services/installer_install.rs}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 保留平台执行结果和重启需求，使用同一产品的安装前后证据核实变更。静态版本、安装记录、文件对象或平台凭据应共同说明效果。无变化、待重启和效果不明均有可重新检查的结果。
2. 普通成功仍走现有已安装应用契约。无可靠实际版本时不凭标签覆盖旧版。原路径仍在、无版本资源但可信变化可确认时保留正常成功路径。
3. MSI 3010/1641 不二次启动，必要时跨重启复核。1602、授权取消、失败和部分结果分别处理。MSIX、Setup、RPM 保留各自证据，非零和信号退出不能凭旧文件报成功。
4. 两端接通状态和后续检查，批量分开统计。避免将 deb 的专用包验证退回通用路径。

## 实施验收清单

- [x] 将原 no-op 测试改为负例，另建真实改变临时程序和版本的正例。断言实际路径、版本、数据库、检查缓存、最终任务状态及启动次数。
- [x] 覆盖无版本资源、更新后低版本、延迟落盘、无进程句柄、目标被其他产品接管、重启后生效及重启后仍无变化。
- [x] 双端相同结论，待核对不伪造成功或重复拉起安装器。类型化错误在 Tauri 拒绝值和 GPUI 回调中保留。

## 边界与交付

16 负责共用结果及 Windows 的重启语义。PKG 平台证据由 30 补齐，真实 Windows/RPM 交接由 36、38 验收。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

实现与阶段证据（Linux 测试宿主）：CoreRuntime 定向安装用例 `e2e_external_installer_update_must_change_the_recorded_program` 在原实现上因 no-op 被误判成功而失败；改后同一入口的无变化/真实替换两个受控 runner 分支通过，核对数据库及保留原先观测版本，不将发行标签作为文件的版本。平台模块 21 个用例通过，包括版本未达到目标及 3010/1641 的结果分类。Tauri IPC 拒绝值区分待验证与待重启。没有执行 Windows MSI、macOS PKG 或宿主 RPM，也未验收重启后的持久化复核、双壳批量统计和全部平台身份，因此完整清单仍开放。

第二轮：在外部执行边界前把原登记代次、实体路径及内容指纹、目标版本、实际下载校验值写入 SQLite；同一代次未核实的再次请求只读检查，绝不重新拉起安装器。非同一包/对象和无路径的首次安装保守转人工核对；正常登记事务同时完成原记录。重启/待核对均在双壳既有历史中可见，不能用于删除或恢复。Linux CoreRuntime 隔离实测 no-op、真实程序变化、3010 后重开同一 SQLite 再点更新（runner 若调用即失败），三条路径通过。未实际重启 Windows 或运行 MSI；真正系统签名/版本资源的验证仍归原生验收。MSI 非零退出不再重新启动交互安装器。

双壳批量回执现对待重启/待核对分别归类为待核对，不算成功、失败或跳过，不移除待升级项。Tauri 相关 5 文件 93/93，包括混合 2 项待核对 + 1 项成功、仅发一次汇总；GPUI 对等回调回归已编写，等待集成侧运行。
- 额外核验：零退出但没有新入口的首次安装返回类型化待核对；首次外部安装有真实入口但没有可观察版本时保留未知，绝不写请求标签。对不变字节重新落盘不作成功证据，多条互异的新增候选保留待核对。隔离 Linux Core 10/10、桌面 12/12（external_ 过滤），包括 3010 后重开同一 SQLite，先无变化，后替换绑定程序并由平台版本读取替身观测 2.0.0，重查成功且从未重新启动安装器。未冒充真实 MSI 或原生版本资源。
- 下载任务合同另有 install_needs_verification / restart_required 两种终态（非成功、失败、取消或传输中）。Tauri/GPUI 现有详情 / 下载行读取该终态，保留在更新清单；取消与重试下载不会重放这类任务。本分支 Core 真入口 11/11、模型线缆序列化 1/1、Tauri 4 文件 91/91 和类型检查通过。先前集成版 GPUI 422/422，包括双 pending 批量；本次新增 GPUI 终态断言待在固定集成路径复验。

- [x] 分项核验：Linux 隔离验证了子进程无变更时保留旧记录、首次安装待验证，以及重启读取 SQLite 后凭已绑定路径的文件变化及注入的版本读数完成核对；不二次启动安装器。Tauri 及集成 GPUI 的批量待核对回执已测；系统重启及原生安装器待验。


- [x] 独立复审修复：绑定更新只有另有同一产品身份，才允许使用实际路径及内容变化确认；正常返回且确证同一产品但无静态版本时保留旧版本。重启或无句柄重新核对必须观察到目标版本。新装启动前持久记录来源产品及候选；重新打开 SQLite 后排除原候选，只有唯一新增且身份与目标版本明确的程序才能完成，拒绝同路径异产品及多候选，且原安装器只启动一次。
- Linux Core 的 external_ 定向 12/12，含上述主链路和旧记录、更新缓存、下载状态断言。Windows 产品信息来自 PE 资源和 MSI 的只读 ProductCode/注册项；这些生产平台适配及实际重启未在原生 Windows 验证。Windows 缺可靠元数据时保留待核对；真实 MSIX 无句柄后恢复仍没有足够独立产品观察。macOS 与 RPM 证据见对应格式工单。

集成候选 c3b50c85 的 GPUI 真队列已执行 batch_preserves_two_pending_receipts_without_retry（含两个不同终态断言），通过。Linux 组件运行不代表 Windows、macOS 原生验证。

5762383f、316bcf1b：Linux 固定 eb352b45 通过 `external_commit_marks_only_the_exact_inactive_pending_snapshot`、`late_inventory_requires_committed_evidence_for_the_exact_pending_attempt`。两种待核对先写真实 SQLite，关闭重开 CoreRuntime，再由 Tauri 实际 IPC 与 GPUI Facade 读历史、两次离线刷新，均不伪造安装、恢复/卸载能力或新的第二次任务。迟到的匹配更新必须由已提交数据库核对标识确认，单次文件 100% 不算。81ed0782 另拒绝已核对回执后的退休传输帧，合法新 attempt 可重新开始。原第二项的真实 MSIX 无句柄安装路径仍保守拒绝；恢复测试中的系统边界只隔离程序运行、产品/版本观察，不代表 Windows 原生部署或 OS 真重启。

按执行入口 01–34 的隔离边界补充签收：独立验收重开真实 CoreRuntime/SQLite，3/3，含旧/无版本、延迟、无进程句柄、异产品、重启后改变或仍旧；双壳真实 Tauri 查询和历史 IPC、GPUI 重开与延迟归约无二次启动；类型化待核对与待重启不伪造成功。真实 Windows App Installer 的部署能力另在 26/36，未将它作为本项已验。上段对“真实 MSIX”的限制不撤回。
