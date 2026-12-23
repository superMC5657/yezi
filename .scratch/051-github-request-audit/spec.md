# YeZi 的 GitHub 请求、缓存与优化优先级

审计基线为 `yezi-main-fixes` 的本地 `main`，提交 `0072fe89`，相对本地 `origin/main` 多 7 个提交。以下区分代码现状、模拟服务测试与建议。请求数只计算指定环节，未测生产延迟、实际点数或流量占比。

## 决策摘要

保留登录态 GraphQL 批量查询和 REST 单资源条件校验。优先避免失败时刷新缓存时间，限制批量失败后的逐仓补查，再按实际流量判断是否合并更多字段。两个客户端共用 `yezi-core/src/services/facades.rs`，请求选择和数据有效性规则放在共享核心，界面负责触发和显示。

## 一次操作会请求什么

下表的登录态指共享核心解析到可用 GitHub Token。具体写操作还需要相应权限。请求次数以本地缓存未命中为前提。

| 操作 | 有 Token | 无 Token | 缓存及例外 |
|---|---|---|---|
| 本地目录搜索、已同步的最近更新榜 | 本地查询 | 本地查询 | 不因筛选或排序逐仓请求 |
| 在线关键词搜索 | GraphQL `search`，按 Star 降序 | REST `/search/repositories` | 匿名普通请求可带 ETag。已登录时整页失败可读旧页 |
| 输入 GitHub URL 或 `owner/repo` | REST `/repos/{owner}/{repo}` | 同左 | 先读本地，直查失败可再走关键词搜索 |
| 本人或指定用户 Star 列表 | GraphQL `viewer/user.starredRepositories`，按标星时间倒序 | 指定用户 REST `/users/{login}/starred` | 匿名不能查本人。可恢复错误可用旧页，本人还可切片推荐同步的百条页 |
| 趋势榜排名 | 新仓榜用 GraphQL 搜索近 182 天公开仓库，取 20 条 | 新仓榜走 REST 搜索，无条件 GET | 日、周、月榜解析 GitHub Trending HTML，其他聚合榜用 DoForce。日报约 1 小时，其余约 12 小时，含少量抖动 |
| 趋势仓库补全 | 每 10 仓一组 GraphQL，取元数据、最新正式版和资产名及大小 | 逐仓 REST 查元数据，可条件 GET | 共享列表并发上限 5。失败优先用旧卡，此阶段不整组转 REST |
| 搜索、Star 等列表补平台 | 未收录且需补查的 GitHub 仓库每 10 仓一组 GraphQL | 逐仓 REST `/releases/latest` | 资产只取前 100 个，仍有下一页或无结论时逐仓补查。明确没有发布也可缓存 |
| 本地库发布信息 | 每 50 仓一组，查 Star、Fork、最新正式版及日期 | 跳过 | 启动、登录、清单同步及每小时检查。同一同步日只查待补仓库，按北京时间 14 点切日，私有结果跳过 |
| 完整详情、安装前校验 | REST 并行读取仓库和最新 Release，按需读取 README | 同左 | 各资源独立校验，列表拿到的版本和资产摘要不足以生成完整安装详情 |
| 已安装或关注应用检查更新 | GitHub 轻量查询走 REST 最新 Release | 同左 | 非强制轻量路径只读本地，显式检查可条件 GET。Node 包管理器条目有 npm 优先分支 |
| 开发者资料 | REST 并行读取用户和仓库列表 | 同左 | 两个独立 ETag |
| 推荐偏好后台同步 | REST `/user/starred`、`/user/repos` 按页校验 | 跳过 | 6 小时冷却，每页 100，每类最多 50 页。标星时间用带 `starred_at` 的媒体类型 |
| 广场讨论和卡片计数 | GraphQL 查询、评论、回复、顶帖及表情。计数每 25 条一组 | REST 只读，讨论主帖和评论分别 GET | 匿名计数 5 分钟内跳过，每次最多 20 条，并发 4。广场 JSON 清单另行下载 |
| 社交操作 | 普通用户关注、查 Star 和点 Star 走 REST。组织关注、查询或创建 Star 分组并加入分组走 GraphQL | 写入需授权 | 不对变更操作套用 GET 的 304 逻辑 |

### 如何估算请求量

- 40 个冷缓存趋势仓库的补全环节，模拟测试为登录 4 次 GraphQL、匿名 40 次 REST。登录结果还包含平台信息，匿名后续可能另查平台。榜单下载、图片和图标探测另计。
- 一页 20 仓全部需要补平台，且一次提交给核心时，登录正常路径为 1 次列表查询加 2 次平台查询，匿名为 1 加 20。测试独立验证了登录补平台 2 次，以及 12 小时内再查新增 0 次。实际数量受已收录条目、界面分批和失败回退影响。
- 搜索和 Star 对界面保留页码。GraphQL 顺序翻页复用上一页游标。进程重启或跨页失去游标时，每次最多跳过 100 条，只请求 `pageInfo`。例如每页 20 条直接去第 8 页，需跳过 140 条，常规为 2 次探路加 1 次取行。
- 已登录的列表失败回退主要读内存页或已有 REST 载荷，不会自动发一次 REST 列表请求。内存最多保留 64 页，按凭据、API 地址、查询、页大小和页码区分。鉴权失败、不可见、限流和普通网络错误的回退规则有区别。旧数据不得续期或跨账号显示。

## ETag 到底何时生效

1. 先由界面缓存、数据库新鲜度或同步周期决定是否发请求。直接命中时网络请求数为零。搜索列表在两端的常规新鲜窗口为 5 分钟，30 分钟内可复用旧列表并重验，完整性也影响命中。另有 Star 持久快照 12 小时、仓库卡 12 小时、完整详情默认 60 分钟。
2. 进入支持条件请求的 GET 后，调用方提供与资源匹配的验证器。通用 HTTP 层只检查 ETag 非空且能构造请求头，不能替业务层判断缓存是否可恢复。搜索和 Star 会先检查旧载荷可解析。URL、页码、页大小、过滤条件或响应格式不同，不能假设可复用同一验证器。
3. 服务器返回 200 时读取新内容，有 ETag 时按端点规则更新。返回 304 时复用已存内容，按路径刷新检查时间。网络失败回退旧内容不等于 304。更新检查遇到 304 且缓存损坏或无法恢复时，具备一次无条件重试路径。
4. 此项目的 GraphQL 请求统一 POST 到 `/graphql`，不发送 `If-None-Match`。列表可把元数据转换成单仓 JSON，以空 ETag 写入 `api_etag_cache`，已有非空 REST ETag 及配对正文一起保留。因此查到表记录不代表下次会发条件请求。

| 操作 | 普通路径 | 显式刷新或特殊路径 |
|---|---|---|
| GitHub 完整详情 | TTL 有效且未落后时复用。需要联网时并行校验 Release 和仓库。版本相同且有 README 时可免查 README | 手动强刷跳过 TTL 并清空本轮预读的三个验证器。安装前重验跳过 TTL，保留验证器 |
| GitHub 轻量检查更新、单仓补平台 | 本地命中先返回 | 进入 Release REST 探测后仍可带 ETag |
| 匿名关键词、单仓直查、匿名趋势补全 | 有匹配缓存时可条件 GET | 强刷不传验证器，仍可保留旧正文供失败回退 |
| 匿名指定用户 Star | 有效页缓存可条件 GET | 核心仍传 ETag，刷新标志不关闭条件请求 |
| 收录清单 | 同同步日且源未变、已有有效数据时通常跳过。跨日按源校验可信快照 | 强刷或客户端版本变化全量读取。镜像重试不带原站 ETag，不采纳镜像 ETag |
| 广场清单、匿名讨论和计数 | 有对应快照或正文时可带 ETag | 强刷跳过验证器 |
| 静态图片 | 本地有效文件优先，默认 30 天 | 已过期且文件仍在时可用 ETag 或 Last-Modified。动态徽章走独立 5 分钟缓存 |

GitHub REST 一般匿名每 IP 60 次/小时，常规用户认证后 5,000 次/小时，搜索另有限额。GraphQL 常规用户每小时 5,000 点，单次查询至少 1 点，复杂度影响计费。两套主配额分开，部分次级限制共享。GitHub 明确承诺的主配额豁免要求正确携带 Authorization 且响应为 304。匿名 304、原始文件站和镜像不能按该承诺估算。304 仍有网络往返，不能用 HTTP 次数推算实际节省的点数。

参考 [GitHub REST 条件请求](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api#use-conditional-requests)、[REST 配额](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api)、[GraphQL 配额与查询成本](https://docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api)。

## 建议排期与验收

本次未发现需要按 P0 紧急处理的已证实故障。P1 优先保证结果可信和故障期间的请求上限，P2 提升可观测性与日常效率，P3 依据数据决定是否投入。工作量为相对估计。

| 级别 | 现状与影响 | 建议和验收 | 工作量 |
|---|---|---|---|
| P1 | 新仓榜将 GraphQL 页转换为仓库列表时丢失 `stale`。同一会话先成功再超时，可能把旧排名当作新结果写入约 12 小时的榜单缓存 | 保留来源状态。先成功、再强刷遇 502 或限流，验证仍显示公开旧榜、返回过期标记、数据库时间不变，恢复后再续期 | 小 |
| P1 | 批量平台查询把传输失败折叠成无结论，丢失限流和剩余预算信息。一个 10 仓组失败可再发 10 次 REST。趋势补全本身没有这种逐仓回退 | 保留错误分类和已成功节点。401、明确限流时停发排队请求并阻止整组转 REST，遵守重试时间。只对资产不完整等单仓问题补查，5xx 设置上限。验收 10 仓 429 后 0 次 REST，单仓资产不完整只补 1 次，切号后无旧写入 | 中 |
| P2 | GraphQL 余量只供部分调用判断能否继续。REST 按主机记录，未区分 `core` 和 `search` | 按凭据会话和 `X-RateLimit-Resource` 分开记录剩余量、重置时间。按场景采集本地命中、200、304、旧数据、补查次数和 P95，避免记录 Token、私仓名及查询正文 | 中 |
| P2 | 强刷的语义分散，部分注释仍将匿名 304 视为免费，或把趋势普通请求描述成只读数据库 | 沿用详情的默认读取、联网重验、无条件重取三种语义。逐入口写契约测试，先保留行为。清单升级、缓存损坏保留全量重取 | 小至中 |
| P2 | 并发列表查同一批平台时共享并发上限，但仍会重复发包。已有测试中两组相同的 60 仓强刷合计 12 次 | 先对同一会话、相同刷新模式、重叠时间内的等价请求合并。完全重叠目标为 6 次，保留顺序、部分失败、取消和切号隔离 | 中 |
| P3 | 深页冷恢复需补游标，搜索与 Star 仍会二次补平台 | 先统计冷跳页和平台缺失率，再评估少量会话内游标检查点或按需合并字段。对比首屏 P95、响应字节和 GraphQL 点数，避免每个列表项固定拉 100 个资产 | 中 |

### 复核位置

以仓库根目录为基准。Tauri 入口在 `apps/tauri/src-tauri/src/commands.rs`。GPUI 入口在 `apps/gpui/src/views/search/search_controller.rs`、`views/favorites/starred_feed/mod.rs`、`views/trends/mod.rs` 和 `stores/app_store/platform.rs`。

- 传输及分页见 `crates/yezi-catalog/src/github/` 下的 `graphql.rs:127`、`http.rs:102`、`list_page.rs:105`、`search.rs:298` 和 `developer_starred.rs:231`。
- 新仓榜状态传递见 `crates/yezi-catalog/src/trends/service.rs:290,499` 和 `github/list_page.rs:151`。批量回退见 `github/repo_batch.rs:263,304`、`repositories/detail_service.rs:1403,1453` 和 `crates/yezi-core/src/services/catalog_detail.rs:117`。
- 详情和缓存见 `crates/yezi-catalog/src/repositories/detail_service.rs:96,695,1338,1953`、`github/detail_fetch/mod.rs:313,623`、`crates/yezi-db/src/etag.rs:109`。清单与本地库见 `crates/yezi-core/src/services/catalog_sync.rs:99,367` 和 `crates/yezi-catalog/src/github/local_releases.rs:53`。
- 场景计数断言见 `crates/yezi-core/src/services/catalog_search.rs:1279` 和 `catalog_detail.rs:1054,1087,1164`。两个 P1 为代码路径推断，现有测试覆盖相关环节，未单独模拟完整故障序列。

### 验证范围

以下定向 Rust 测试通过，yezi-catalog 166 项，yezi-core 42 项。未启动客户端或使用真实 GitHub 账号压测。

```powershell
cargo test --locked --offline -p yezi-catalog -p yezi-core --lib --quiet -- graphql keyword_search_ fetch_page_ repo_batch local_release detail_service::tests catalog_detail::batch_tests multisource_tests trend_enrich_ new_board_queries release_fetch::tests developer_profile_tests discussions::tests recommend::tests mirror_never_conditional
```