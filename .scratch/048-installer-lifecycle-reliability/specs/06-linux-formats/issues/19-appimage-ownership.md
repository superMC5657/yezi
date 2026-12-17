# Issue 19 · 外部 AppImage 更新不得获得卸载权限

Status: ready-for-agent
Blocked by: none

[S06 · Linux AppImage、便携版与 RPM](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-07**。没有直接前置。直接后续为 [38](../../10-native/issues/38-linux-formats.md)。原生验证见 [38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

把外部程序置于 backup/yezi-apps/foo/My.AppImage，只授权更新。旧实现会把实例改记为 YeziPortable，未授予移除权却可进入自管卸载预览。

## 生产入口

- `installer/{tools.rs:117,tools.rs:281,plan.rs:592,plan.rs:702,engine.rs:998,engine.rs:1313,uninstall.rs:560}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 将已确认的实例归属贯穿导入、绑定、规划、替换和记账。外部与自管双向核对，历史目录名只用于发现，不能覆盖持久化的明确归属。
2. 文件变化、绑定过期、实例变化、包管理器接管时复验。把需要重新核对的旧记录与可信自管记录区分开，不能按路径批量改写归属。
3. 验证失败保留原文件、同目录邻居及恢复证据。沿用现有一次绑定和原位更新，禁止自动取得移除权。

## 实施验收清单

- [ ] 按原路径反例和普通目录各做完整扫描导入、仅更新绑定、两次更新、重启及卸载预览。实例始终 external_inplace、external，没有新增 removal_grant，不能隔离外部程序。
- [ ] 真正的自管 AppImage 仍可更新并在独立确认后移除。被其他包接管的文件不能用旧绑定更新。
- [ ] 对旧错误归属样本验证无法确证时不自动获得移除权，提供可重新核对路径。

## 边界与交付

按 ADR-0035、0039 区分外部应用、可单独授权的独立文件和 YeZi 自管对象。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux：归属不再从目录名推定；原位提交要求应用范围、实例归属、路径和文件凭据一致，并重新检查包管理归属。生产安装入口以临时库和本地 HTTP 连续更新了普通外部文件两次，实例保持 external，未产生移除授权。未测试原生窗口、扫描重启以及全部旧库迁移场景。
