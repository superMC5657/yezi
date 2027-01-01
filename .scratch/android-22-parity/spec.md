# Android 22 · 全功能对照与发布验收

[总规格](../android-client/spec.md) · 前置 [21](../android-21-client-update/spec.md)

**交付目标**　逐项证明 Android 与桌面共享行为一致，记录平台差异和未通过项。

## 用户路径与行为约定

以 [功能对照表](../android-client/coverage.md) 标注的提交为基线，按验收提交重新枚举两个桌面端的页面、菜单、设置、快捷动作、命令、事件和 GPUI 独有入口。新增的非桌面专属功能必须补工单和验证。不能用「已有同名页面」替代失败、离线和恢复路径的核对。

对同一份固定数据分别运行核心契约、Tauri、GPUI 和 Android 场景。业务分歧默认沿用 Tauri，采纳 GPUI 行为须有证据和共同回归。系统交互允许不同操作方式，用户看到的结果、可继续的操作与失败原因必须明确。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，逐项核对各渠道的能力边界，单列 iOS 迁移证据。Apple 环境缺口不改变 Android 的通过或失败结论。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，以同一提交的设备截图和操作记录核对各条旅程。区分通用界面、系统界面与能力缺失时的呈现。

## 实施工单

- [01 · 核对命令、页面与设置覆盖](issues/01-audit.md)
- [02 · 跨功能场景与设备回归](issues/02-journeys.md)
- [03 · 构建完整候选与记录发布结论](issues/03-candidate.md)

## 跨端验收

复跑 08 全部发布检查，并将设备矩阵扩展到 09–21。只在共享能力具备证据且没有未解释差异时标为完整候选。此步不实际发布。

[src/lib.rs](../../apps/tauri/src-tauri/src/lib.rs) · [src/views](../../apps/gpui/src/views) · [services/facades.rs](../../crates/yezi-core/src/services/facades.rs) · [android-client/coverage.md](../../.scratch/android-client/coverage.md)
