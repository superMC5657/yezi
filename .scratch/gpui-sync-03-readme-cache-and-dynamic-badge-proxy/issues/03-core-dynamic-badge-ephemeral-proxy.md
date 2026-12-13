# Issue 03: `yezi-core` 动态徽章短时代理（5 分钟 TTL、有界临时缓存、不入库）

Status: resolved
Blocked by: —

## Summary

在 `crates/yezi-core/src/github/asset_fetch.rs` 中将动态徽章（`shields.io` / `shields` / `camo` / `badge` / `workflow` 且扩展名在白名单内）从直接拒绝升级为 **GPUI 原生短时代理缓存**（5 分钟 TTL、256 条 / 8 MiB 上限、同键单飞去重、独立临时目录 `cache/assets-dynamic/`、绝不写入 `asset_cache` SQLite 表或 30 天持久池），并同步更新 `ADR-0025` 与 `CoreRuntime` 启动清理。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/github/asset_fetch.rs`
  - `crates/yezi-core/src/runtime.rs`（启动期清理遗留的 `cache/assets-dynamic/` 临时文件）
  - `docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md`
- Do not modify:
  - `crates/yezi-gpui/**`（归 Issue 04）

## Implementation Details

1. **参考基线与 GPUI 契约适配**：
   - 参考 `git show 1a17b7e4 -- src-tauri/src/github/asset_fetch.rs`（及 `75eb5895` 的 `filter_map` clippy 写法 `if v.expires_at <= now { Some(k.clone()) } else { None }`），将返回形态由 WebView 的 `data:` URI 适配为 `yezi-core` 统一的本地绝对路径 `Result<PathBuf, String>`。
2. **动态代理候选判定（`is_dynamic_proxy_candidate`）**：
   - 条件：`http://` 或 `https://` + `is_dynamic_asset_url(trimmed)` + `url_ext_allowed(trimmed)`（无后缀如 `https://img.shields.io/badge/YeZi-demo-111111` 经 `url_ext_allowed` 放行，下载后用 `is_valid_image` 与魔数/Content-Type 嗅探确定 `.svg`/`.png` 等扩展名）。
   - `should_cache_asset` 保持仅对非动态持久资产返回 `true`（避免混淆 30 天持久路径）。
3. **短时有界缓存（`DynamicAssetCache` + `cache/assets-dynamic/`）**：
   - 常量：`DYNAMIC_ASSET_TTL_SECS = 5 * 60`、`DYNAMIC_ASSET_MAX_ENTRIES = 256`、`DYNAMIC_ASSET_MAX_BYTES = 8 * 1024 * 1024`。
   - 内存表记录 `{ path: PathBuf, size_bytes: usize, expires_at: i64, inserted_seq: u64 }`，命中时检查 `expires_at > now && path.is_file()`。
   - 未命中时通过 `ASSET_FLIGHTS.join(format!("dynamic|{}", cache_stem(&normalized)))` 单飞去重拉取（使用无令牌图标/CDN 池 `fetch_remote_asset`，单文件上限 `MAX_ASSET_BYTES = 5 MiB`，`is_valid_image` 魔数校验）。
   - 写入独立临时子目录 `<data_dir>/cache/assets-dynamic/<stem>.<ext>`（先写 `.tmp` 再原子重命名），**严禁写入 `cache/assets/` 与 SQLite `asset_cache` 表**。
   - TTL 过期或超 256 条 / 8 MiB 按 FIFO 淘汰时同步异步/尽力删除对应临时文件；`CoreRuntime::bootstrap` 启动时清理 `<data_dir>/cache/assets-dynamic/` 遗留目录内容，确保跨重启零持久化残留。
   - 下载失败、超限或非合法图片返回 `Err(...)`，前端据此优雅回退本地仿制徽章或透明占位。
4. **文档同步**：
   - 更新 `docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md` 中 §2.7 描述，准确反映动态徽章短时代理（5 分钟 TTL、256 条 / 8 MiB、`cache/assets-dynamic/` 临时落盘不入库）及 GPUI 本地路径渲染链路。

## Acceptance Criteria

- [x] `asset_fetch.rs` 新增/更新单测覆盖：
  - 动态徽章 URL（含无后缀 `img.shields.io/badge/...` 返回 SVG 及带 `.png` 后缀）首次请求命中上游并返回 `cache/assets-dynamic/` 本地有效文件路径；
  - 5 分钟 TTL 内二次请求零上游命中，且 `cache/assets/` 持久目录与 `asset_cache` DB 表零写入；
  - 并发同 URL 请求仅触发 1 次上游拉取（单飞去重）；
  - TTL 过期、超过条目/字节上限淘汰及失败 URL 正确清理与返回错误；
  - 启动期 `purge_dynamic_asset_dir` 清理遗留临时文件；
- [x] `cargo test -p yezi-core github::asset_fetch` 与 `cargo clippy -p yezi-core --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `e831cd9`, `84149df`.
