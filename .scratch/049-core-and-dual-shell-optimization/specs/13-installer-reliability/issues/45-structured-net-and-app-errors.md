# Issue 45 · 结构化 `NetError` / `AppError` 消除 `String` 错误与中文文案匹配

Status: ready-for-agent
Blocked by: 32, 41

[S13 · 安装恢复、扫描与错误分类](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [32](../../10-http-requests/issues/32-unified-http-executor.md)（S10）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。直接后续为 [46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）。

## 目标与复现输入

1. `yezi-net` 与 `yezi-catalog` 超过 90 个函数返回 `Result<T, String>`，跨越 `AppResult` 边界时被 `From<String>` 吞成 `AppErrorKind::Other`，丢失网络/限流/鉴权/解析分类；
2. 存在直接匹配本地化中文字符串驱动控制流的代码：
   - `detail_service.rs:136,809`：`Err(e) if e == RELEASE_CACHE_MOVED`（`"发布缓存已并发更新，请刷新应用详情"`）；
   - `catalog_service/sync.rs:59-70`：`message.starts_with("解析本地收录清单 JSON 失败") || message.contains("解析收录清单 JSON 失败")`；
3. `yezi-db/src/custom_apps.rs:689-786` 重复定义了 4 个几乎完全相同的 2 变体错误枚举；`cache.rs:93,177,272,457` 与 `launchpad.rs:152` 滥用 `rusqlite::Error::ToSqlConversionFailure` 夹带输入校验错误；
4. `developer_starred.rs:224` 退化为 `Result<_, (String, bool)>`，`oauth/star.rs:222` 退化为嵌套 `Result<Result<_, _>, String>`。

## 生产入口

- `crates/yezi-net/src/error.rs`（新增）
- `crates/yezi-db/src/{error.rs,custom_apps.rs:685-790,cache.rs:85-465,launchpad.rs:145-165}`
- `crates/yezi-catalog/src/{repositories/detail_service.rs,github/{catalog_service/sync.rs,developer_starred.rs,discussions.rs},oauth/star.rs,trends/models.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/error.rs` 定义 `NetError`（`thiserror::Error`）：`Transport`、`Timeout`、`HttpStatus { status, host, message }`、`RateLimited { host, retry_after_ms }`、`AuthExpired { host }`、`BodyTooLarge { limit }`、`Json`、`InvalidUrl`、`Proxy`，保持人类可读 `Display` 文案。
2. 在 `crates/yezi-db/src/error.rs` 扩展 `AppError` / `AppErrorKind`：
   - 新增 `CacheMoved`、`ManifestParse(String)`、`RateLimited { host, retry_after_ms }`、`AuthExpired(String)`、`DatabaseInternal(String)`、`CustomAppTransition(String)`；
   - 合并 `custom_apps.rs` 的 4 个重复错误枚举为 `AppResult<CustomAppEntry>`；
   - 将 `cache.rs` 与 `launchpad.rs` 中的 `ToSqlConversionFailure` 输入校验改为返回 `AppError::InvalidInput`（相应 DAO 返回 `AppResult<_>`）。
3. 迁移 `yezi-net` 与 `yezi-catalog` 内部核心函数返回 `Result<_, NetError>` / `AppResult<_>`：
   - `detail_service.rs:136` 改为 `Err(AppError::CacheMoved)` 枚举匹配；
   - `catalog_service/sync.rs:59-70` 改为 `AppError::ManifestParse(_)` 枚举匹配；
   - 替换 `developer_starred.rs` 的 `(String, bool)` 与 `oauth/star.rs` 的嵌套 `Result` 为显式错误变体。
4. 保留 `Serialize for AppError` 对前端 Tauri 既有错误文本契约的完全兼容（不破坏 `apps/tauri` 任何前端错误解析）。

## 实施验收清单

- [ ] 上述业务路径零基于中文错误文案字符串比对（`==` / `starts_with` / `contains`）的业务逻辑分支。
- [ ] 删除 `custom_apps.rs` 中 4 个重复 2 变体错误枚举与 `cache.rs`/`launchpad.rs` 的 `ToSqlConversionFailure` 校验滥用。
- [ ] 新增 `NetError` → `AppError` 分类映射单元测试（验证 `RateLimited`、`AuthExpired`、`CacheMoved`、`ManifestParse`、`InvalidInput` 的 `AppErrorKind` 与兼容 `Display`）。
- [ ] `cargo test --locked --workspace --no-fail-fast`、`pnpm --dir apps/tauri test` 全绿。

## 边界与交付

严格遵守 ADR-0037：`yezi-db` 绝不依赖 `yezi-net`，`NetError -> AppError` 转换实现放在 `yezi-catalog`/`yezi-desktop` 的本地映射函数中完成。

## Comments

- 未签收，未实施全面结构化错误迁移。32 已通过；41 仍受 39 阻塞。保持现有错误行为，不把已有分类器和安装回归算成本票。
