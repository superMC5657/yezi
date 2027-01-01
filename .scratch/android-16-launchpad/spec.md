# Android 16 · 开源广场、讨论与作品投稿

[总规格](../android-client/spec.md) · 前置 [15](../android-15-catalog-editor/spec.md) · [下一步 17](../android-17-management/spec.md)

**交付目标**　用户能发现新作品，阅读讨论、回复和表达反馈，作者能预检并提交作品。

## 用户路径与行为约定

底部导航接入「广场」。仅进入页面或收到广场链接时加载独立清单。置顶推荐与普通流一起搜索、过滤、计数和去重，赞助恒带标识，到期撤出。快照、讨论热度和投稿绝不自动写入精选目录、本地库或推荐信号。

有绑定的作品先进入讨论，可继续进入详情，或从讨论头部打开已校验的 QQ 群和 Discord 邀请。无绑定时卡片进入详情，互动按钮按桌面规则使用有效外链。匿名只读和登录交互共享同一帖子的身份。沿用 053 的 GitHub Discussions 能力，不把尚未落地的 054 实时聊天当作桌面基线。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，广场内容、讨论和投稿不依赖安装桥。作品的平台信息仅供展示与筛选。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，作品流用标题、作者和自荐语建立层级。讨论突出正文与回复对象，投稿和次要动作按需展开。

## 实施工单

- [01 · 置顶、作品流和讨论热度](issues/01-feed.md)
- [02 · 阅读讨论和作者跳转](issues/02-read.md)
- [03 · 评论、回复、顶帖与表情](issues/03-write.md)
- [04 · 邀请校验、投稿预检与网页提交](issues/04-submit.md)

## 跨端验收

本步从列表与解析后的广场定位动作验证讨论、作者及详情路径。19 接入系统深链与分享后复跑外部唤起。用固定响应验证读写及投稿，不在真实仓库自动发帖。

[views/LaunchpadView](../../apps/tauri/src/views/LaunchpadView) · [views/launchpad](../../apps/gpui/src/views/launchpad) · [053-launchpad-creation/spec.md](../../.scratch/053-launchpad-creation/spec.md) · [adr/0029-launchpad-social-discovery-and-isolated-manifest.md](../../docs/adr/0029-launchpad-social-discovery-and-isolated-manifest.md)
