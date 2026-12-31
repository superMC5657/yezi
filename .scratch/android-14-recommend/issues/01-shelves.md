# Android 14-01 · 兴趣种子与推荐货架

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [13-04](../../android-13-library/issues/04-profile.md)

## 交付

实现兴趣选择及修改、今日为你、因为你、分类推荐、探索和新入库等核心实际返回的区块。支持推荐理由、最近浏览和编辑精选。

桌面行为参照 `get_featured_page`、`save_interest_seeds`。

## 验收

- [ ] 同次进入顺序稳定，重新进入可轮换。货架不重复，排除已安装、收藏或关注的项目。
- [ ] 无兴趣、信号不足、双开关关闭和本地条目不足时仍有可解释的页面。

## Comments
