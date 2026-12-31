# Android 16-01 · 置顶、作品流和讨论热度

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [15-04](../../android-15-catalog-editor/issues/04-issue.md)

## 交付

实现刷新、作品搜索、分类、平台统计及推荐、最新、讨论热度排序，展示作者自荐语、版本、Star、安装和分享入口。跨端共用排序与过滤契约。

桌面行为参照 `get_launchpad_feed`、`sync_launchpad_discussions`。

## 验收

- [ ] 置顶去重、到期、清单为空、刷新保留卡片、失效缓存与平台全不选均对齐桌面。
- [ ] 安装入口按 [04 的包名依据](../../android-04-assets/spec.md) 和实际设备能力判断。仅在广场展示的项目不能凭投稿内容获得安装授权。
- [ ] 失败后可回到最后有效快照，冷启动不主动请求广场，赞助不进入精选。

## Comments
