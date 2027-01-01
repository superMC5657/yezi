# Android 11-02 · 多源搜索、平替与历史

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-01](./01-platform.md)

## 交付

支持关键词、别名、仓库坐标及 URL、开源平替与在线更多结果。沿用 ForgeProvider 已支持的来源、许可条件与去重规则。实现搜索历史回填、单条删除和清空。

桌面行为参照 `search_apps`、`search_apps_online`、`get_search_list_cache`、`save_search_list_cache`、`record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [x] 验证搜索展开、筛选、清除和返回。软键盘打开时结果可滚动，收起搜索后恢复原列表位置，已选条件有可见提示。
- [x] 无 APK 元数据也可搜索未收录仓库。切换平台后旧分页不能混入新结果。
- [x] 固定混合样本验证商业名称召回开源项目，重复坐标去重，追加页失败可重试。
- [x] 连续输入、离线重开、清空后旧请求返回，不恢复已清除的历史或过期列表。

## Comments

### 2027-01-01 · Android 11 本地开发验证

按原票分诊并实现，基线 `d76de07c`，产品 `715ced90`。GPUI 中的查询规范化、缓存键、时效和平替说明移到核心，两端共用。移动端通过 `browse_apps`、`search_online`、`search_history` 调用。

1. **通过。** 搜索覆盖在当前视图上，筛选和排序保持可见。[设备](../evidence/device.md)上软键盘弹出后视口由 818 降到 523，结果可滚动，底部导航可用。关闭搜索回到原视图、已加载页数和位置。搜索按钮随标题滚动，能打开搜索的位置都在列表顶部附近。
2. **通过。** 设备联网搜到未收录仓库，不依赖 APK 元数据。切换平台只改变筛选，旧查询和旧分页的回复按查询与序号丢弃。
3. **通过。** 固定样本用商业名称召回开源项目并标明可替代的软件，本地与在线、页与页之间按规范坐标去重。追加失败保留列表并单独重试。设备两页共 39 项，无重复。
4. **通过。** 连续输入只保留最后一次查询。离线重开读到带时间的旧页。历史编辑依次执行，清空后旧回复不恢复记录，重启后仍为空。

仓库坐标和完整 URL 可离线命中已收录项目，也可联网查询。不带协议的 `github.com/a/b` 与桌面一样按普通关键词处理。「移入收录」依赖 15，衔接点见[开发验证](../evidence/README.md#与规格的差别和衔接)。

[提交与规格差别](../evidence/README.md) · [测试](../evidence/tests.md) · [设备](../evidence/device.md) · [截图](../evidence/visual.md)。正式评审未执行。
