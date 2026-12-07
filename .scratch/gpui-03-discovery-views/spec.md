# Feature Spec (Group 3): 发现域六大核心视图迁移（Discovery Views）

> 状态：Implemented（5 个 Issue 核心视图、Store、单测与 GPUI headless 测试已落地；部分在线翻页测试、趋势页/广场页交互与边界细节待后续复审收口）
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 前置依赖：Group 2（[`.scratch/gpui-02-design-system-and-shell/spec.md`](../gpui-02-design-system-and-shell/spec.md)）
> 关联契约：`CONTEXT.md`（双维目录筛选、精选货架与本地亲和度画像、最新入库、趋势榜、广场、开源平替元数据、单仓富卡派生缓存、搜索列表缓存）、`docs/count-display.md`、`docs/notifications.md`、ADR-0011/0014/0015/0021/0023/0024/0026/0027/0029/0030/0031。
> React 对照源：`git show gpui-baseline:<path>`；`main` 上的后续前端修改按 `parity-ledger.md` 同步（见路线图 §3）。

---

## 1. 范围与视图清单

本组完成侧栏「发现（Discovery）」分组下全部 **6 个内容面** 的 GPUI 原生实现（注：`收录页 PendingView` 与草稿编辑强联动本地库管理，放在 Group 4 实现）：

1. **精选页（`FeaturedView`，`home` 默认态）**：`HeroBanner` + 冷启动 `InterestPicker` + 可解释 `FeaturedShelf` 货架（含负反馈 `FeedbackMenu`）+ `RecentStrip` 最近浏览 + `visitSeed` 每次进入换批轮换。
2. **搜索结果页（`SearchResultsView`，`home` 搜索态）**：本地精选与本地库即时检索（含开源平替关键词命中）+ 显式触发在线 GitHub 搜索 + `SearchListCache` 分页 + 上拉/按钮加载更多 + `RepoEnrichCache` 与 `IconFetch` 搜索通道水合。
3. **最新入库（`LatestView`，`latest`）**：7d / 30d / 90d 时间窗切换 + 后端 `allowedIds` 预过滤分页 + `matched_ids` 侧栏平台分布上报 + 精准标题 `<CountBadge>` + 时间窗空态 / 平台筛空分流。
4. **分类浏览（`CategoriesView`，`categories`）**：10 大功能分类大厅（各分类可用数与预览图标）+ 单分类子页（首帧稳定显示精确总数角标、上报该分类平台分布、`allowedIds` 预过滤分页）。
5. **趋势榜（`TrendsView`，`trends`）**：6 大榜单（`daily / weekly / monthly / new / rising / healthy`）持久化记忆 + 语言/分类筛选 + `get_trend_board` SWR 缓存与降级横幅 + `enrich_trend_repos` 批量富卡与 `IconFetch` 趋势通道世代门控。
6. **广场（`LaunchpadView`，`launchpad`）**：置顶推荐（`Spotlight`，恒带单色 `.status-tag`）+ 最新上架流 + 三档排序（`recommended / latest / discussions`）+ 作者自荐语引用块 + 乐观 Star/顶帖（未登录引导账号设置）+ 讨论脉冲同步 + 深链聚焦高亮，与 `catalog_apps` 物理隔离。

---

## 2. 跨视图统一约束

- **全站设备平台筛选闭环**：全部 6 个视图严格响应 `PlatformFilterStore.selected_platforms`；因平台筛空（底层数据集非空）一律展示带「重置设备筛选」按钮的 `FilterEmptyState`；
- **侧栏平台分布动态上报**：离开视图自动重置为 `None`（回落全库分布）；进入最新入库（当前时间窗）、分类子页（当前分类）、趋势榜（当前榜单）、广场（置顶 ∪ 新品流）、搜索态（本地 ∪ 在线去重）分别上报本作用域的 6 平台计数；
- **零 WebView 直连与统一图标通道**：全部列表卡片均走 `AppIcon` / `CachedAvatar` 本地路径渲染，流式补图经 `IconStore` 四路 `IconLane` 世代门控（切换榜单/搜索词/标签页立即作废旧批次）；
- **数量显示零违例**：严格执行 `docs/count-display.md`，分页列表标题角标取后端精确 `total`（绝不取当前已加载切片长度）；
- **弹窗解耦**：本组只派发 `OpenModal::*` 指令（Group 2 Issue 06），弹窗实现在 Group 5；本组验收以指令派发为准，端到端联调在 Group 6 Issue 04 回归中完成。

---

## 3. 实施 Issue 拆分与依赖拓扑

本组 5 个 Issue 全部仅依赖 Group 2 完成，彼此**完全可并行实施**：

```text
                        [Group 2 完成]
       ┌────────┬──────────┼──────────┬────────┐
       ▼        ▼          ▼          ▼        ▼
[01 精选页] [02 搜索结果] [03 最新&分类] [04 趋势榜] [05 广场]
```

1. [`01-featured-view-and-local-recommendation.md`](./issues/01-featured-view-and-local-recommendation.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
2. [`02-search-results-view-and-online-search.md`](./issues/02-search-results-view-and-online-search.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
3. [`03-latest-and-categories-views.md`](./issues/03-latest-and-categories-views.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
4. [`04-trends-view-and-enrichment-pipeline.md`](./issues/04-trends-view-and-enrichment-pipeline.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
5. [`05-launchpad-view-and-social-feed.md`](./issues/05-launchpad-view-and-social-feed.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）

---

## 4. 整体验收标准

- 6 大发现视图在 `MainShellView` 中均可正常切换、滚动记忆；点击卡片 / 作者正确派发 `OpenModal::AppDetail` / `OpenModal::DeveloperProfile`；收藏 / 快捷安装 / 移入收录可用；
- 所有发现视图的标题角标、侧栏平台分布计数、筛选空态与分页加载严格通过对应单测与 GPUI headless 渲染测试；
- `cargo test -p yezi-gpui` 与 `cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
