# Android 11 · 发现、在线搜索与趋势开发验证

2027-01-01，Windows x64，`dev-android`，开发前基线 `d76de07c`。本页和同目录的测试、设备、截图记录开发期构建 `715ced90`。评审修复改动了产品代码，最终提交、检查和安装包见[评审记录](review/README.md)。范围为 11-01 至 11-03。

[平台与最新](../issues/01-platform.md) · [搜索](../issues/02-search.md) · [趋势](../issues/03-trends.md) · [测试](tests.md) · [设备](device.md) · [界面截图](visual.md)

## 提交

| 提交 | 内容 |
| --- | --- |
| `00dbe41e` | 六榜语言筛选、榜单取得时间、回退旧榜时保留失败原因 |
| `22048d7e` | 共享发现列表、分类总览、在线搜索分页、趋势富卡行，GPUI 的在线缓存规则提到核心复用 |
| `79f152ed` `c52e1f67` | 移动命令、发现页、前端测试与回放场景 |
| `fc9fb657` | Trending 简介解码 HTML 实体，等待富卡的项目用同一名称 |
| `f68b39b1` | 空列表引导到更宽时间档、分类或全部平台 |
| `5781abed` | 最大字号窄屏下标签页、标题操作和来源标签换行 |
| `fda521c9` | 构建指南和 ADR-0014 |
| `715ced90` | 恢复联网或重新进入趋势页时，重新加载失败的榜单、富卡和平台 |

## 桌面入口与共享路径

| 桌面命令 | 桌面与核心路径 | 移动命令 |
| --- | --- | --- |
| `get_category_apps`、`get_latest_catalog_apps`、`search_apps` | 目录查询、平台过滤与最新时间档在 yezi-core 与 yezi-catalog | `browse_apps`、`browse_categories`，经 [catalog_discover](../../../crates/yezi-core/src/services/catalog_discover.rs) |
| `get_platforms_lite`、`get_platforms_lite_batch` | 平台补查与负缓存 | `app_platforms` |
| `search_apps_online`、`get_search_list_cache`、`save_search_list_cache` | 两壳各自编排分页和缓存。查询规范化、缓存键、时效、错误分类和平替说明原在 GPUI，现由核心提供，GPUI 改为引用 | `search_online`，经 [online_search](../../../crates/yezi-core/src/services/online_search.rs) |
| `record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query` | 搜索历史门面 | `search_history`，一次编辑并返回整份列表 |
| `get_trend_board`、`enrich_trend_repos`、`get_repo_cards_batch` | 趋势服务与 `repo_card_cache` | `trend_board`、`trend_cards`，经 [trends_cache](../../../crates/yezi-core/src/services/trends_cache.rs) |

搜索、趋势和 Star 列表读写同一份 `repo_card_cache`。移动端上一版的 `browse_prefix` 由 `discover` 取代。

## 与规格的差别和衔接

1. **移入收录。** 收录草稿属于 15。列表标出「未收录」，详情给出来源和收录状态，没有放不可用的按钮。15 从详情「收录状态」一行和未收录行接入。两处只有规范仓库 ID，`move_in_to_draft` 接收完整的 `AppSummary`，由 15 在核心内按 ID 取回摘要，或改用 `draft_from_repo`。已在 [15-01](../../android-15-catalog-editor/issues/01-draft.md) 注明。
2. **分享。** 属于 19。非 Android 项目可查看、可收藏，分享未提供。11-01 第四条的分享部分留给 [19-03](../../android-19-share/issues/03-badge.md) 复验。
3. **榜单分类。** 六个上游都不提供分类。分类筛选按收录目录进行，并设「未收录」一项，弹窗内有说明。
4. **榜单语言。** 开发前 rising、healthy 忽略语言参数。现在六榜都生效，这两榜在同一份文档上筛选，不增加请求。
5. **平台未知。** 桌面把查询失败归入「其他」。移动端按规格分开处理：未知项不计入任何平台，只要选了平台就显示并注明「正在确认平台」或「平台未确认」，确认没有安装包才归入「其他」。规则记录在 [ADR-0045](../../../docs/adr/0045-mobile-platform-boundaries.md#能力与动作)。
6. **在线搜索由用户发起。** 与桌面一致，回车只记录历史，点「在线搜索」才联网。在线结果没有目录分类，不受分类筛选影响，界面有说明。
7. **分类总览。** 放在「分类」弹窗，列出数量和三个代表应用，选中后进入该分类的列表。系统返回先关弹窗，再回来源页。

## 剩余限制

- 匿名 GitHub 配额每小时 60 次。六榜连续浏览后很快用完，未收录项目会显示「仓库信息加载失败」或「平台未确认」并可重试。失败原因写在各行，限流时提供账号入口。
- 没有 ARM64 真机和 iOS 设备。三组场景中的 iOS 为宿主模拟。上架渠道和正式签名仍按 [08](../../android-08-release/evidence/decision.md) 受阻。
