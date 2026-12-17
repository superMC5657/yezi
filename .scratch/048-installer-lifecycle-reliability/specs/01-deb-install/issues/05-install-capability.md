# Issue 05 · 由共享核心给两个壳提供安装能力和可用动作

Status: resolved
Blocked by: none

[S01 · deb 选包、封存与系统授权](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-06**。没有直接前置。直接后续为 [17](../../05-selection-results/issues/17-asset-compatibility.md)、[35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

Linux 前端按 OS 给 deb、rpm、AppImage 提供安装，但当前设备可能没有工具或资产架构不兼容。

## 生产入口

- `installer/{plan.rs:982,platform/linux.rs,tools.rs}`
- `crates/yezi-core/src/services/{facades.rs,installer_query.rs}`
- `apps/tauri/src/utils/appHelper.ts:203`
- `apps/gpui/src/utils/app_helper.rs:121`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 从现有规划与宿主探测复用只读、无提权的能力判断。分别表达安装、原位更新、仅下载及可否卸载。提供原因码和未知状态，避免只用发行版名称或静态扩展名判断。
2. 通过 Core 和两个壳接入主按钮、构建资产列表、卡片、首页、重试及批量入口。避免逐卡启动进程，宿主环境变化后允许刷新。最终执行仍由规划器复核。
3. 缺少卸载 helper 只影响该卸载能力，无授权代理探测结果不确定时允许真实系统授权尝试。保留其他平台和跨平台仅下载。

## 实施验收清单

- [x] 在可控工具环境覆盖仅 dpkg、仅 rpm、两者并存、两者皆无、缺 pkexec、缺 helper、未知架构和明确错误架构。可预判的不兼容操作不发起无用下载。
- [x] 两壳同一输入得到相同动作和原因。迟到探测不能覆盖已切换应用，运行时新安装工具后可恢复能力。
- [x] 测试实际后端执行结果与前端入口一致。无关便携版、MSIX 及跨 OS 的仅下载能力无损。

## 边界与交付

不为每个平台创建第二套前端规则。已知架构做前置筛选，实际文件交给对应安装器核验。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

- 基线 f55ee5d5，Linux：Release 详情从当前宿主一次读取工具能力，投影按资产返回安装、更新、仅下载和卸载状态。远端和持久化详情中的能力声明会被丢弃。安装/更新在请求资产正文前重验；卸载助手缺失不阻止 deb 安装，未知桌面授权会话仍可尝试。两壳详情主动作读取这一投影；未加载详情的卡片、重试、批量受共用执行入口保护。
- 隔离回归：`cargo test --locked -p yezi-desktop -p yezi-core --lib capabilit`，本地 HTTP Release、临时 SQLite 和下载目录、可控工具能力：Core 1/1、Desktop 2/2。覆盖矩阵、刷新和远端禁写。Tauri `vitest run src/utils/appHelper.assets.test.ts src/components/AppDetailModal/AppDetailModal.i18n.test.tsx`：60/60。未在此处实跑 GPUI 原生控件、卡片外观和双壳迟到切换，不将这些项计为通过。
- 卡片（含首页精选与广场）在既有按钮上批读本地 SQLite，不发起详情请求；已知不可安装改进详情，未查到或失败时保持原入口，执行前另行复核。只显示当前键；聚合每批 ≤128，不逐卡起进程，回到 Tauri 窗口会刷新。Core SQLite/本地 HTTP 种子用例 1/1，包含禁用→恢复、私有/缺失或过期不返回。Tauri 卡片、首页、广场 137/137，包含切换时旧回执与刷新恢复；类型检查通过。GPUI 同用门面，原生操作仍由独立平台验收。
- 两壳资产行现有元信息显示本机安装能力的具体原因，卸载助手缺失仅注明“卸载需使用系统包管理器”。Tauri DOM 用例实际切换中英文，并在释放工具后只保留卸载提示：资产和详情 61/61。GPUI 上一集成的 422 项实测包含卡片门控；本次新增原因文案与资产抽屉绘制核对，在固定集成路径单独复验。

- [x] 分项核验：定向 Core 实测拒绝不兼容安装且不下载；两壳保留可用卡片动作。Tauri 实测按资产显示安装或移除的不同原因。新增 GPUI 资产行渲染断言留给集成复核。

集成候选 c3b50c85 已实际执行 asset_drawer_projects_local_block_only_on_affected_rows 和 local_asset_reason_copy_separates_installation_from_removal_in_both_locales，均通过；浏览器 Demo 对没有宿主事实返回未知，命令对齐 4/4。


- 无窗口 Linux 集成 e0fb3eae 中 GPUI 实际资产控件的刷新与切换通过；Tauri 对同一不可安装→恢复条件、迟到的旧详情回执及原因显示也通过。真实 Core 在 ea8b3fcc 拒绝将 Windows 资产交给 Linux 安装，拒绝前没有下载请求；显式下载可保存同一份已校验字节（文件名遵循仓库前缀），不增加安装记录。Tauri 为 DOM 实测、GPUI 为实际离屏渲染，不替代原生 35–38。


最后一项分开验收，下载与注册不是同一能力：

| 用户路径 | 确认证据与范围 |
| --- | --- |
| 已兼容、无关的 Linux 便携版 | 真实 Core 在私有目录验证 AppImage/便携包的安装、升级或仅下载选择，没有把正常路径改成仅下载。见 19、21 的实际部署与原数据保留；图形原生入口见 38。 |
| 跨系统资产 | host_capability_blocks_cross_platform_install_but_not_explicit_download 在 Linux 模拟 Windows 构建：安装前返回错平台且无正文 GET；原显式下载入口落相同字节，无安装记录，已实测。 |
| Windows MSIX / MSIXBundle 的明确仅下载 | external_windows_app_packages_are_download_only_before_transfer_and_handoff 验证在 Windows 视角自动与手选均不触发安装器。加入的正例从本地 HTTP 通过同一显式下载入口核对两个格式的 SHA 和字节，等待固定集成复验。 |
| MSIX 安装或注册、Linux/Windows/macOS 原生应用交互 | MSIX 在 26 是交给 Windows 应用安装程序的明确手动能力，不属于下载验收；原生注册、UAC、图形交互保留给 35–38。 |

独立验收：已实跑真实 Core 安装能力与私有 HTTP 下载矩阵。两种 Windows 包仅下载得到与源相同的字节，明确拒绝的安装无无用传输或回执。两壳实际控件、迟到回执和重新探测已验证；系统注册及原生机器矩阵归 35–38。
