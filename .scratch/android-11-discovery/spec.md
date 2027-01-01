# Android 11 · 全平台发现、在线搜索与趋势

[总规格](../android-client/spec.md) · 前置 [10](../android-10-account/spec.md) · [下一步 12](../android-12-detail/spec.md)

**交付目标**　手机默认展示 Android，也能浏览其他平台、查找开源平替和未收录仓库，查看最新与趋势。

## 用户路径与行为约定

「发现」承载分类、最新、趋势与全局搜索。首次默认 Android，可切换全部、单选、多选及空选择。按页面当前数据统计各平台数量，设备过滤独立于分类和关键词。查看其他平台不会改变设备真实安装能力。

列表用有序 ID 和共享卡片数据恢复。平台未知、明确不支持与待加载分别处理。对同一批卡片合并补探。本地与远端同一规范 ID 只显示一次，远端未收录项目保留来源和「移入收录」入口。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，首次筛选取运行平台，Android 默认 Android。筛选、来源支持和设备动作相互独立。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，搜索按需展开，分类、平台与排序显示当前选择。最新和趋势沿用同一种项目行，榜单选项按需展示。

## 实施工单

- [01 · 平台面板、分类与最新](issues/01-platform.md)
- [02 · 多源搜索、平替与历史](issues/02-search.md)
- [03 · 趋势六榜与仓库富卡](issues/03-trends.md)

## 跨端验收

选择空平台后重置，跨平台搜索一个未收录项目，再切换趋势和最新。返回时筛选、排序、分页及滚动位置一致。

[views/SearchResultsView.tsx](../../apps/tauri/src/views/SearchResultsView.tsx) · [views/trends](../../apps/gpui/src/views/trends) · [services/catalog_search.rs](../../crates/yezi-core/src/services/catalog_search.rs) · [adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md](../../docs/adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md)
