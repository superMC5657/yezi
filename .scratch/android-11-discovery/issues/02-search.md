# Android 11-02 · 多源搜索、平替与历史

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-01](./01-platform.md)

## 交付

支持关键词、别名、仓库坐标及 URL、开源平替与在线更多结果。沿用 ForgeProvider 已支持的来源、许可条件与去重规则。实现搜索历史回填、单条删除和清空。

桌面行为参照 `search_apps`、`search_apps_online`、`get_search_list_cache`、`save_search_list_cache`、`record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 验证搜索展开、筛选、清除和返回。软键盘打开时结果可滚动，收起搜索后恢复原列表位置，已选条件有可见提示。
- [ ] 无 APK 元数据也可搜索未收录仓库。切换平台后旧分页不能混入新结果。
- [ ] 固定混合样本验证商业名称召回开源项目，重复坐标去重，追加页失败可重试。
- [ ] 连续输入、离线重开、清空后旧请求返回，不恢复已清除的历史或过期列表。

## Comments
