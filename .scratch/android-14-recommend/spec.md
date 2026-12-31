# Android 14 · 个性化精选与隐私控制

[总规格](../android-client/spec.md) · 前置 [13](../android-13-library/spec.md) · [下一步 15](../android-15-catalog-editor/spec.md)

**交付目标**　用户能选择兴趣、了解推荐理由、调整偏好和关闭推荐信号。

## 用户路径与行为约定

首页沿用核心的关闭、冷启动、少量信号和充分信号四档。兴趣种子、推荐理由、访问种子及去重策略由同一查询处理。手机屏幕旋转与返回详情不算重新进入首页。

用户画像页展示本地偏好、信号来源及上次同步状态。两个隐私开关分别控制本地行为和 GitHub 信号，不把应用清单或本地画像上传。关闭信号、清除负反馈和删除收藏是独立操作。

## 实施工单

- [01 · 兴趣种子与推荐货架](issues/01-shelves.md)
- [02 · 信号同步与画像看板](issues/02-privacy.md)
- [03 · 减少推荐与清空反馈](issues/03-feedback.md)

## 跨端验收

给三个客户端输入相同目录、时间、访问种子、平台和画像，比较推荐项目、顺序及解释。用不同账号验证同步不会串入前一账号的数据。

[views/FeaturedView.tsx](../../apps/tauri/src/views/FeaturedView.tsx) · [views/featured](../../apps/gpui/src/views/featured) · [crates/yezi-recommend](../../crates/yezi-recommend) · [adr/0024-affinity-scoring-v2-and-shelf-sampling.md](../../docs/adr/0024-affinity-scoring-v2-and-shelf-sampling.md)
