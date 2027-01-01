# Android 17 · 我的应用、更新规则与批量操作

[总规格](../android-client/spec.md) · 前置 [16](../android-16-launchpad/spec.md) · [下一步 18](../android-18-background/spec.md)

**交付目标**　用户能纳管可见应用，按规则检查更新，查看变更并逐项确认批量升级。

## 用户路径与行为约定

在 07 的记录上扩展「全部、更新、锁定」标签、应用内搜索、平台筛选、排序、变更日志和更新数量。隐藏条目从普通列表移除，但可以从规则管理恢复。跳过只影响指定版本，锁定停止检测，三种规则可单独撤销。

系统包信息是实际安装版本的依据。用户可修正无法识别的关联记录的展示版本，不能覆盖系统版本码、签名判断或授权。Android 的[包可见性限制](https://developer.android.com/training/package-visibility/declaring)意味着不能以查不到推定卸载。只对授权可见的条目提供批量纳管。用户可复制真实包名或打开系统应用信息。叶子自身由 21 管理，不进入普通应用批量升级或卸载流程。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，分别判断已装应用查询、纳管、打开、安装与卸载是否可用。查询受限时保留发版关注和原管理记录。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，应用列表显示当前版本、目标版本与状态。批量模式集中呈现选中项和下一步，破坏性操作单独确认。

## 实施工单

- [01 · 可见应用匹配、版本与失效关联](issues/01-inventory.md)
- [02 · 更新规则与管理视图](issues/02-rules.md)
- [03 · 流式检查与全部更新](issues/03-batch.md)
- [04 · 卸载记录与受控文件清理](issues/04-history.md)

## 跨端验收

以已安装、外部安装、已跳过、已锁定、已隐藏和查询受限的混合样本比较列表与进度。确认中途换仓、单包失败、取消剩余项时不误报整批完成。

[views/InstalledView.tsx](../../apps/tauri/src/views/InstalledView.tsx) · [views/installed](../../apps/gpui/src/views/installed) · [services/updates_rules.rs](../../crates/yezi-core/src/services/updates_rules.rs) · [adr/0022-my-apps-merges-installed-and-updates.md](../../docs/adr/0022-my-apps-merges-installed-and-updates.md)
