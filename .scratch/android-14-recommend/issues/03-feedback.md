# Android 14-03 · 减少推荐与清空反馈

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [14-02](./02-privacy.md)

## 交付

补齐卡片的「不感兴趣」「少推这类」和看板清空。按项目与分类分别保存，刷新可见货架和解释。

桌面行为参照 `dismiss_featured`、`clear_feed_feedback`。

## 验收

- [ ] 再次进入首页能复现反馈效果。清空后保留兴趣、收藏、关注和更新隐藏规则。
- [ ] 模拟失败和连续操作，计数及可见项目与最后一次成功写入一致。

## Comments
