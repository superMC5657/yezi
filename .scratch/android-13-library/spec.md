# Android 13 · 收藏、关注、GitHub Star 与开发者

[总规格](../android-client/spec.md) · 前置 [12](../android-12-detail/spec.md) · [下一步 14](../android-14-recommend/spec.md)

**交付目标**　用户能分别管理本地收藏、发版关注和 GitHub Star，查看开发者并关注作者。

## 用户路径与行为约定

「我的」保留本地收藏、关注、GitHub Star 三个标签。应用关注决定叶子里的发版提醒，Star 与关注开发者写入 GitHub。三类动作相互独立，成功后所有引用同一项目的页面一起更新。账号退出不清除本地关系。

沿用 [ADR-0019](../../docs/adr/0019-asset-manual-cache-and-non-asset-auto-fetch.md) 的手动刷新语义。Star 支持按用户名查询公开列表和批量加入本地收藏。首次加载、用户点击刷新和新提醒进入页面分别处理。未收录仓库使用缓存富卡，提供 15 的「移入收录」入口。18 只负责将核心已经确认的提醒投递给系统。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，收藏、关注与 Star 以项目或仓库为准。系统通知、已装应用查询能力和安装渠道不决定列表内容。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，收藏、关注和 Star 共用列表结构，保留各自的筛选和空状态。作者资料与仓库列表分层展示。

## 实施工单

- [01 · 三个来源与未收录条目](issues/01-tabs.md)
- [02 · 发版提醒与已忽略列表](issues/02-watch.md)
- [03 · GitHub Star 列表与仓库操作](issues/03-star.md)
- [04 · 开发者主页和关注作者](issues/04-profile.md)

## 跨端验收

用未收录项目依次收藏、关注、Star，再切换账号和断网重开。验证三个来源可分别撤销，作者关注不改变项目关注。

[views/FavoritesView.tsx](../../apps/tauri/src/views/FavoritesView.tsx) · [views/favorites](../../apps/gpui/src/views/favorites) · [modals/developer_profile](../../apps/gpui/src/modals/developer_profile) · [services/history.rs](../../crates/yezi-core/src/services/history.rs)
