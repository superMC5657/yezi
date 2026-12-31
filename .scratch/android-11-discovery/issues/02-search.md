# Android 11-02 · 多源搜索、平替与历史

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-01](./01-platform.md)

## 交付

支持关键词、别名、仓库坐标及 URL、开源平替与在线更多结果。沿用 ForgeProvider 已支持的来源、许可条件与去重规则。实现搜索历史回填、单条删除和清空。

桌面行为参照 `search_apps`、`search_apps_online`、`get_search_list_cache`、`save_search_list_cache`、`record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query`。

## 验收

- [ ] 固定混合样本验证商业名称召回开源项目，重复坐标去重，追加页失败可重试。
- [ ] 连续输入、离线重开、清空后旧请求返回，不恢复已清除的历史或过期列表。

## Comments
