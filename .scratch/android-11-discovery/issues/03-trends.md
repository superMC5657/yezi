# Android 11-03 · 趋势六榜与仓库富卡

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-02](./02-search.md)

## 交付

接入 daily、weekly、monthly、new、rising、healthy 六榜，按榜单能力开放语言、分类、刷新和缓存降级，补齐未收录仓库信息。

桌面行为参照 `enrich_trend_repos`、`get_trend_board`、`get_repo_cards_batch`。

## 验收

- [ ] 上游未提供周期增量时不以总 Star 代替。空榜、限流、超时、单项失败与过期缓存可区分。
- [ ] 切榜后上一榜的异步富卡不得改写当前顺序。搜索、趋势和 Star 列表共用缓存。

## Comments
