# Android 19 · 协议深链、合集与分享徽章

[总规格](../android-client/spec.md) · 前置 [18](../android-18-background/spec.md) · [下一步 20](../android-20-data/spec.md)

**交付目标**　用户能从外部链接进入指定内容，分享项目和合集，预览后选择要安装的应用。

## 用户路径与行为约定

[Android 深链入口](https://developer.android.com/training/app-links/create-deeplinks)只负责交付 URI，统一调用现有 DeepLinkParser。冷启动等核心就绪再导航，热启动按接收次序处理。支持详情、安装意图、搜索、开发者、指定视图、广场定位及合集。安装意图只进入可撤销的确认流程。

用户从本地收藏、关注和我的应用挑选项目，填写标题、备注，复制链接或 Markdown。合集预览可全部加入收藏，也可另外勾选安装。按模型限制处理数量、长度、去重与规范坐标。合集只包含公开项目标识和用户填写的文字。跨平台可查看，设备不兼容或缺少凭据时禁止安装。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，核心解析链接，移动导航按当前能力处理动作。外部输入不能赋予安装权限。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，深链进入明确的目标页，合集先预览再选择。分享内容与操作分区，保留离线预览。

## 实施工单

- [01 · 统一处理深链与导航恢复](issues/01-routes.md)
- [02 · 合集生成、解析与勾选安装](issues/02-collection.md)
- [03 · 单项目徽章、复制和系统分享](issues/03-badge.md)

## 跨端验收

用桌面生成的链接在手机冷启动和热启动打开，再将手机生成的链接交给两个桌面壳解析。结果身份与顺序一致，无隐式下载或外部写入。

[hooks/useDeepLink.ts](../../apps/tauri/src/app/hooks/useDeepLink.ts) · [modals/collection_preview.rs](../../apps/gpui/src/modals/collection_preview.rs) · [modals/share_badge.rs](../../apps/gpui/src/modals/share_badge.rs) · [src/deeplink.rs](../../crates/yezi-model/src/deeplink.rs)
