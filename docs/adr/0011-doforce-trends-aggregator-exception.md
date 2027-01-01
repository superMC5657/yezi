# ADR-0011: doforce 趋势聚合源例外（绕过 ForgeProvider 的 Rust 直取通道）

- 状态: Accepted
- 日期: 2026-10-04
- 关联: ADR-0006（多 Forge 生态支持）、ADR-0002（直连 API 与镜像管道）

## 背景

趋势榜单的 `rising` / `healthy` 两榜需要“周期增量”速度口径（各仓库在本周期内新增 star 数），
而各 Forge 官方 REST API 均不提供廉价可用的聚合增量字段；逐仓拉取事件时间线再聚合的配额与
延迟成本不可接受。同时 WebView 内 `fetch` 受 CORS 限制，无法直取第三方聚合源。

`https://trend.doforce.dpdns.org/repo` 为公开的趋势聚合 API（无需 key），单次返回全量快照，
条目自带 `change` 真实增量字段（统计当日新增），恰好满足两榜“一次抓取、各自排序”的需求。

## 决策

1. **例外许可**：仅趋势数据层允许经 Rust 命令 `get_trend_board`（`crates/yezi-catalog/src/trends/` 内部 `http::fetch_trends_text`）直取
   `trend.doforce.dpdns.org`，不经过 ADR-0006 的 `ForgeProvider` 抽象。
   该内部通道为 SSRF 收紧的专用链路：仅 `https`、三主源 host 白名单
  （`github.com`、`api.github.com` 见 `crates/yezi-catalog/src/trends/http.rs` 的 `TRENDS_GITHUB_HOSTS`，外加 `[trends].doforce_url` 对应的 `crate::proxy::trend_host()`）。doforce 直连优先
  （5s，per-client `no_proxy`，不耗代理流量），超时、传输错误或 5xx 且存在系统代理时
   经系统代理重试一次（6s）；`github.com` / `api.github.com` 单跳 10s（见 ADR-0025 §2.4）。
   `TrendFetchError` 携带可机读 `TrendErrorKind` 与结构化诊断上下文，由上层 `trends/service.rs` 统一以宽事件记录，完整 URL 永不回显（query 不记日志）。
2. **一榜一源、无降级链**：`rising` 按 `change` 降序、`healthy` 按 `forks + change`
   代理分降序，共享同一次抓取（单飞 + 12h 共享缓存）；主源失败即按
   `error`/`empty` 契约返回，绝不回退本地加权假榜；429 恰好重试一次
  （`Retry-After`，上限 60s，超限直接 error）。
3. **不扩展例外**：应用发现、下载、更新链路仍严格走 `ForgeProvider`；
   任何新增直取 host 必须修订本 ADR 并同步更新 Rust 侧白名单与单测。

## 后果

- 正面：两榜增量口径真实（`change` 实测值，缺失即 `undefined` 不伪造，界面标为「今日」），远端命中压到最低。
- 风险：第三方聚合源可用性不受控；doforce 若失效，两榜如实展示错误面板与重试入口，不做静默 fallback。
- 信任边界：doforce 数据仅用于榜单展示，不进入安装/校验链；直连与系统代理回退两跳均无凭据随行。

## 未收录行 enrichment 复用搜索链路

- 趋势榜单中不在收录库的仓库，展示时经 Rust 命令 `enrich_trend_repos` 批量补齐为搜索式 `AppSummary`（`fetch_online_repo_with_etag_outcome` → `fallback_summary` 口径：空图标 initials 回退、分类猜测、`platforms=[]`（随后经前端 `get_platforms_lite` 异步推导）、`verified=false`；命中 `api_etag_cache` 时在 12 小时软 TTL 内零网络返回，满 12 小时发送 `If-None-Match` 条件校验并经 `304` 续期）。
- 非新例外：复用搜索链路与配额/鉴权（`resolve_active_github_token` + `notify_rate_limit`；`trends::http::fetch_trends_text` 仅对允许宿主 `api.github.com` 附加活跃 Token，`trend.doforce.dpdns.org` 与 `github.com` 严禁随行凭据），无新增 host、无 `ForgeProvider` 旁路；并发上限 5、单仓 10s 熔断、入参上限 40，单仓失败落 `None`（前端保留占位于未完成列表，榜单永不因此变空）。
- 前端 12h 记忆（与 doforce 快照同 TTL）；右按钮直开 GitHub，不调安装链；卡片主点击走详情（目录外坐标经 `external_synth` 解析）。
