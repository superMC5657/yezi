# ADR-0021：最新视图的收录时间倒排与最近更新榜

- 状态：Accepted
- 日期：2026-10-22
- 关联：ADR-0007（开放清单与 TTL 缓存）、ADR-0009（清单仓库解耦）、ADR-0010（规范应用标识）、ADR-0013（Feed 契约）、ADR-0017（本地自维护草稿 overlay）
- 范围：`yezi-catalog` 每日刷新（写入 `released_at`）+ 后端（`CatalogItem` / `AppCore` 携带 `added_at` 与 `released_at`、`custom_apps` overlay 投影回填、`get_latest_catalog_apps` IPC 命令与内存倒排）+ 前端（`latest` 独立一级视图、侧栏导航、分段选项卡、触底加载与空态兜底）

## 1. 背景

`catalog.json` 规范中包含每个应用收录进入精选库的日期字段 `added_at`（ISO `YYYY-MM-DD` 格式），在 Rust 运行时类型 (`CatalogItem` / `AppCore`) 及前端 `AppSummary` 中显式建模，提供按收录时效性探索应用的能力。

用户需要一个发现新应用的通道：按收录时间看“最近一周”、“最近一个月”、“最近一季度”入库的应用，以及看近期刚发版的活跃应用。收录按批次进行，单靠 `added_at` 会出现空档，较早收录但仍活跃的应用也不会再出现，因此另设「最近更新」。

## 2. 决策

### 2.1 独立一级视图与侧栏导航 (`latest`)
1. **视图注册**：在 `src/types/index.ts` 中将 `latest` 纳入 `VIEW_TYPES` 契约，排在 `home` 与 `categories` 之间：
   ```ts
   export const VIEW_TYPES = [
     'home',
     'latest',
     'categories',
     'trends',
     'pending',
     'installed',
     'updates',
     'favorites',
     'settings',
   ] as const;
   ```
2. **侧栏归属**：归属 `discovery`（发现）分组，中文名「最新」，英文名「Latest」，图标采用 Fluent 单色矢量微图标，遵循 D4 去彩单色设计规范。

### 2.2 预设时间分桶与状态机
1. **分段控制 (Segmented Control)**：提供 3 档收录时间窗与 1 个「最近更新」标签。收录时间窗（标签保持 `7 天`、`30 天`、`90 天`，实际区间按 0~7、7~30、30~90 划分，避免极新应用在多档位重复霸榜；不设「全部」档，全量浏览交给「分类浏览」与「精选发现」）：
   - `7d`：最近 7 天 (实际范围 `[0, 7]` 天，含跨时区 -1 天抖动容差)
   - `30d`：最近 30 天 (实际范围 `(7, 30]` 天，**默认激活态**，与 7d 严格互斥去重)
   - `90d`：最近 90 天 (实际范围 `(30, 90]` 天，时效上限，与 30d 严格互斥去重)
2. **最近更新**：位于 `90 天` 右侧，取 `released_at` 在最近 7 天内的应用（`RECENT_RELEASE_DAYS`），不看收录时间，允许与收录时间窗重复。远端与本地库使用同一套筛选和排序。缺少正式 Release 日期的应用不参与。
3. **空态兜底**：当选定时间段暂无新收录时，渲染 `FilterEmptyState`，并提供向更宽档位递进的快速引导：`7d` 给「切换至最近 30 天」+「切换至最近 90 天」，`30d` 给「切换至最近 90 天」，`90d` 已是上限给出明确上限文案并引导跳转「分类浏览」，「最近更新」同样引导跳转「分类浏览」，杜绝死胡同。

### 2.3 倒排与并列保质规则 (Ties Breaking)
1. **一级主序**：收录时间窗按 `added_at DESC`，最近更新按 `released_at DESC`（严格由近及远）。
2. **二级次序**：`stars DESC`（GitHub Star 数降序）。
   - **决策权衡**：`catalog.json` 中同一收录日期往往对应批量维护的多款应用（如批量入库批次），仅按名称字典序排列容易使低Star条目占据头部；引入 Star 数次级降序可在保证时效倒排的前提下，确保列表呈现高水准与实用性。
3. **三级保底**：`id ASC`（确定性字母序，保证分页与触底加载不发生乱序或卡片重复）。

### 2.4 领域模型与本地收录兼顾 (Domain Modeling & Overlay Alignment)
1. **契约定义**：
   - `CatalogItem` 与 `AppCore` 定义可选 `added_at` 字段：
     ```rust
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub added_at: Option<String>,
     ```
   - 前端 `AppSummary` 包含 `added_at?: string;`。
2. **本地自维护条目兼容与读写隔离**：
   - 本地 `custom_apps` 表存储的是 Unix 整数 `created_at`。
   - 在 `CatalogService::sync_collected_from_db` 与合并视图投影时，将 `created_at` 统一转换为 `YYYY-MM-DD` 格式回填入 `added_at`，确保用户自维护的本地应用无缝参与「最新入库」倒排，遵循 ADR-0017 库内成员同权原则。
   - **读写隔离与生态防污染**：`added_at` 回填严格属于只读侧投影。本地 SQLite 中的 `payload_json` 在暂存写入（`upsert_custom_app_payload`）以及向上游生态仓库提交收录 Issue/PR（`normalize_pr_item`）时均强制剥离 `added_at`，杜绝本地时间伪充官方收录日期污染上游生态。

### 2.5 发布时间 `released_at`
1. **来源**：`yezi-catalog` 每日刷新时随 `default_version` 一并写入，取 GitHub 最新正式 Release 的发布时间（`publishedAt`）的 UTC 日期。不取 tag 时间：tag 需要额外查询，且可能早于正式发布。
2. **清单维护**。刷新脚本通过 GraphQL 串行查询，每批至多 50 个仓库。构建脚本丢弃 `apps/` 手填日期，仅当版本匹配时继承聚合清单中的日期。可省略日期，显式空值、空串和非法日期校验失败。
3. **升级同步**。数据库 v15 迁移清除旧快照 ETag 和同步日。每个新客户端版本首次启动均按 ADR-0007 完整请求清单。远端应用只使用清单提供的日期。
4. **本地库同步**。启动或设置页同步清单后、GitHub 登录成功后，以及运行期间每小时检查发现跨过同步日时，Core 对未归档的 `collected`、`local_collected`、`submitted` 条目按仓库独立计日，北京时间 14:00 切日。有 GitHub 凭据时串行分批查询，每批至多 50 个，记录公开仓库的 Star、Fork、最新正式版标签和 UTC 发布日期。未登录时复用按需查询的 `releases/latest` 缓存，避免逐仓后台请求。比 GraphQL 快照更新的有效 REST 正式版载荷优先。按规范仓库 ID 合并不同大小写的端点，取最近确认的有效载荷。
5. **撤版与失败**。明确返回 `latestRelease: null` 时清除发版日期，保留安装用默认版本。单仓字段错误沿用旧数据，成功仓库独立记录同步日。限流时保留本批无错误的仓库，停止后续批次。请求期间发生登录会话或目录版本变化则丢弃结果。同步数据仅叠加在目录投影上，草稿保存、备份恢复和 Issue 提交均不能写入发布时间。收录成员没有变化，因此不推进目录版本，进行中的详情与更新检查照常完成。同一仓库的在途详情若与新同步的版本冲突或遇到撤版，只作为过期数据展示，不回写缓存和目录；仅当列表可见的 Star、Fork、版本或日期有变化时广播 `CatalogSynced`。
6. **详情与目录一致性**。本地库确认版本变化或撤版时，冲突的完整详情立即过期，保留旧资产供离线查看。离线详情不能回写本地库列表。完整详情、轻量更新检查和平台探测确认正式版后，若本地条目的版本或发布日期有变化，Core 在提交后更新内存并广播 `CatalogSynced`。
7. **列表刷新**。打开、切换或翻页均只读取内存目录。清单或本地库更新后，即使 ID 集合相同，收录或发布日期变更也要重取第一页及全平台匹配 ID。打开详情只更新 Star 等实时字段，不重置已加载的页。续页以 `rankedIds` 传回首屏的 `matched_ids`，只用于稳定排序，条目和展示字段仍从当前可见目录读取。旧请求迟到的结果与错误不得覆盖当前页。

### 2.6 IPC 架构与分页性能
1. **命令契约**：
   ```rust
   #[tauri::command(rename_all = "camelCase")]
   pub fn get_latest_catalog_apps(
       state: State<'_, AppState>,
       since_days: Option<u32>,
       min_days: Option<u32>,
       max_days: Option<u32>,
       recent_releases: Option<bool>, // true 时按 released_at 取最近更新，忽略收录时间窗
       page: Option<u32>,
       per_page: Option<u32>,
       allowed_ids: Option<Vec<String>>,
       ranked_ids: Option<Vec<String>>,
   ) -> crate::AppResult<FeedPage>
   ```
2. **纯内存零网络执行**：
   - 数据源为 `CatalogService::merged_summaries()`（已合并远端与本地库）；
   - 在内存中过滤用户设置的隐藏规则应用（`hidden_rule_ids`，与首页 Feed 一致）；
   - 执行日期比对截断（公历天数差，含 `diff >= -1` 跨时区容差）与 `日期 DESC, stars DESC, id ASC` 确定性排序；
   - 复用 `paginate_feed` 窗口计算逻辑，返回 `FeedPage { items, total, has_more, matched_ids }`，首屏秒开，支持触底无限加载。

### 2.7 前端卡片透出与国际化规范
1. **卡片透出**：仅「最近更新」标签下的卡片显示发版时间（如「3 天前更新」），说明应用入列的原因；收录时间窗下的卡片不显示收录日期。
2. **国际化要求**：所有统计、加载中、错误与重试文案严格接入 `zh-CN` 与 `en-US` 语言包，严禁裸写硬编码字符串。
