# 统一日志（yezi logging）

> 范围：本项目内落盘日志（[z_log.rs](../crates/yezi-core/src/z_log.rs) 与 [log_support.rs](../crates/yezi-core/src/log_support.rs)）。**不上报**：自动上报网络开关默认关闭，
> 仅落盘 + 导出。禁止引入 tracing / sentry / 自动上报。

## 1. 落盘目录（OS 路径）

由 `yezi_core::z_log::log_dir(&rt.paths)` 解析，遵循 `[app].channel` 隔离规则（`preview` 为 `com.yezi.app.preview`，`stable` 为 `com.yezi.app`）：

| OS | LogDir（`<配置目录>/logs`） |
|---|---|
| Windows | `%APPDATA%/<effective_id>/logs`（或 `<YEZI_DATA_DIR>/logs`） |
| macOS | `~/Library/Application Support/<effective_id>/logs` |
| Linux | `$XDG_CONFIG_HOME/<effective_id>/logs` 或 `~/.config/<effective_id>/logs` |

首次启动时幂等将历史日志目录（Windows `%LOCALAPPDATA%/<effective_id>/logs`、macOS `~/Library/Logs/<effective_id>`、Linux `$XDG_DATA_HOME/<effective_id>/logs`）与 Linux 旧数据目录（`config.toml`、`yezi.db*`、`icons/`、`cache/`）静默迁入配置目录。

运行时路径通过 `CoreRuntime.paths.log_dir` 获取（供设置页定位与日志打包导出）。

## 2. dev / release 矩阵

| | release | dev（`debug_assertions` / `YEZI_LOG=debug`） |
|---|---|---|
| 日志 targets（`z_log::init_standalone`） | 仅滚动文件（`Level::Info`） | `Stdout` + 滚动文件（`Level::Debug`） |
| 宽事件诊断扩展（`WideEvent`） | 仅输出核心字段（操作/对象/结果/耗时/短原因） | **不增加行数**，在同一行追加 `steps=`、`url=`、`rate=`、缓存与淘汰原因 |
| 单文件与轮转 | 单文件 5MB 滚动（`rotation_keep_count = 5`，取自 `config.toml [logging]`） | 同左 |
| 时区策略 | 本地时区 | 同左 |
| 第三方降噪 | `reqwest` / `hyper` / `h2` / `rustls` / `gpui` 系噪声过滤为 `Warn` | 同左 |

## 3. 行格式与领域标签

统一格式：`[YYYY-MM-DD HH:MM:SS][LVL][tag] <event> <k=v...>`

- **级别短标签**：等宽 3 字符 `INF` / `WRN` / `ERR` / `DBG`。
- **会话 ID（`sid`）**：仅启动横幅 `[app] start ... sid=...` 记录一次，不在每行重复。
- **链路 ID（`t=...`）**：不使用 `thread_local!`，长耗时并发任务（如下载、安装）显式生成并传递 6 位 `new_trace_id()`。
- **领域短标签 `[tag]`**（`z_log::domain_tag` 统一映射）：
  - `app`：启动横幅、配置/DB 异常、Panic、用户数据导入、深链解析失败
  - `catalog`：清单同步、自定义源审计、License Gate 审计
  - `launchpad`：广场清单同步、快照降级、条目规范校验与讨论区通道
  - `search`：在线搜索与直查
  - `detail`：应用详情、Multi-Forge、`platforms-lite` 失败降级、Star 列表分页（`starred page ok/stale`）
  - `trends`：抓榜失败 / 429 限流 / 截断 / enrich 部分缺席汇总；doforce 经系统代理回退的抓取带 `via=proxy`
  - `download`：安装包下载起止、镜像自动兜底、SHA-256 校验失败、本地命中跳过
  - `installer`：安装/卸载起止、MSI 静默降级向导、用户取消、幽灵应用隐藏
  - `updater`：批量更新检查汇总、单项失败
  - `self_update`：客户端自更新清单拉取、签名校验与安装交接
  - `scanner`：本地软件扫描汇总
  - `oauth`：OAuth 登录/登出、401 过期（30s 去重）、403 禁用、轮询/刷新失败
  - `network`：镜像切换、测速、Host API 限流低水位/耗尽、无效代理地址、系统代理变更（`proxy changed`，只含 host 摘要）
  - `ui`：原生界面异常与状态告警

## 4. 宽事件（Wide Event）与 Dev 诊断设计

- **一件事一行**：底层 HTTP（`github/http.rs`、`forge/*`、`github/search.rs`、`github/readme_fetch.rs`）不直接打印多行日志，而是通过 `HttpDiag` / `DetailFetchDiag` 将状态码、耗时与脱敏 URL 回传上层，由 `WideEvent` 统一发射 **1 行**。
- **Dev 增量诊断**：通过 `WideEvent::dev` / `dev_url` / `step` 仅在 `is_dev_mode()` 生效时在同一行追加：
  - 缓存与决策原因（如 `cache_why=ttl_hit`、`chk=no_asset` / `filtered(...)`）
  - 子阶段耗时拆解（如 `steps=rel:200(873ms),repo:200(842ms),readme:200(442ms),icon:simple-icons,chk:skip(no_asset),db:3ms`）
  - 完整脱敏 `url='...'` 与剩余配额 `rate=56/60`

## 5. 脱敏（redact）

由 `z_log::redact` 与 `log_support::sanitize_url` 统一执行：

- 邮箱掩码 `***@***`；`code` / `device_code` / `user_code` / `api_key` 系掩码（不误杀 `vscode` 等路径段）；`Bearer` / `Token` 后跟凭据掩码为 `***`；
- URL 脱敏保留协议、Host、Path 及安全查询参数（`q=`、`per_page=`、`sort=`），仅对敏感签名/令牌 query 键替换为 `***`；`short_reason` 剥离错误回显的签名 query 后截断首行。

## 6. 保留、清理与导出（prune 14d / 25MB）

- `z_log::prune` 在 `CoreRuntime::bootstrap` 中执行：配额取自 `config.toml [logging]`（`keep_days = 14`、`max_total_mb = 25`、`max_single_file_mb = 5`、`rotation_keep_count = 5`）。仅清理 `*.log` / `*.log.bak`，不动 `.zip`、`.json` 与业务 SQLite（`yezi.db`）。
- 导出接口：`z_log::export_log_bundle(log_dir, out_path)`（打包前再过一次 `redact()`）；由 `yezi-gpui` 调用 GPUI 原生保存对话框（`prompt_for_new_path`）让用户选择保存位置。
- 禁止将日志写入业务 SQLite；`yezi.db` 打开失败回退内存库时在 `CoreRuntime::bootstrap` 中记一条 `[ERR][app] db open failed fallback to in-memory`。

## 7. 静默策略（禁止刷屏点位）

- 下载进度回调、字节流循环：零日志（走 `CoreEvent::DownloadProgress` 事件）。
- 后台图标补探（`icons/fetch.rs`、`icons/probe.rs`）、单张图标下载/404/格式校验（`icons/mod.rs`、`asset_fetch.rs`）：零独立日志，详情图标来源仅折叠在 `[detail]` 宽事件的 Dev `steps` 中。
- 高频状态流水：本地 0~5ms 搜索（`search_apps`）、DB-only 快照读（`get_cached_updates`）、Trends 正常抓榜/缓存命中/`lite-skip`、页面切换、常规 Toast 提示、OAuth 正常轮询过程，一律静音不落盘。
- 业务代码禁用 `println!` / `eprint!` / `dbg!`。
