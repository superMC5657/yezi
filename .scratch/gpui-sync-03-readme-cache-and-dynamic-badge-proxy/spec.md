# Feature Spec: README 缓存一致性与刷新竞态修复 + 动态徽章 Rust 代理

> 状态：Ready for Implementation
> 对标 `main` 提交：`7f7ecd96`、`1a17b7e4`、`75eb5895`（`asset_fetch` clippy 清理）
> 关联契约：`CONTEXT.md`（应用详情、缓存生存时效、D2、D5、D10）、ADR-0007、ADR-0025

---

## 1. 现状与缺口

对比 `main` 的 `7f7ecd96` 与 `1a17b7e4`，`gpui` 分支在详情 README 缓存一致性与动态徽章渲染上存在两类高优先级缺陷：

### 1.1 README 变体缓存陈旧、TTL=0 失效、OAuth 登出残留与并发刷新竞态（`7f7ecd96`）
1. **后端缺少世代（epoch）隔离与内存变体备忘**：
   - `crates/yezi-core/src/github/readme_fetch.rs` 的 `DEFAULT_BRANCH_CACHE` / `ROOT_PATHS_CACHE` 不感知 `ttl_secs <= 0`（设为不缓存时仍回写缓存），也没有全局/按应用的世代屏障；
   - `oauth::revoke_oauth_session` 登出或 401 失效时未清除内存 README 缓存，私有仓库默认分支/根目录/变体残留内存；
   - `services/catalog_detail.rs::get_readme_variants` 无 `force_refresh` 参数，逻辑也未收口到 `repositories/detail_service.rs::resolve_readme_variants`；
   - 并发打开详情时若 `get_readme_variants` 先于 `get_app_details` 完成，后者 `upsert_app_detail` 会把 `readme_variants_json` 覆写回 `NULL`。
2. **GPUI 详情弹窗刷新竞态**：
   - `crates/yezi-gpui/src/modals/app_detail/mod.rs` 在 `begin_load_for_current(force_refresh = true)` 时同时触发 `load_detail(true)` 与不带 `force_refresh` 的 `load_readme_variants()`，后者既会命中旧缓存，又会与正在进行的强制详情刷新发生竞态，且不会在强制刷新后穿透重拉 README 变体。

### 1.2 动态徽章在 GPUI 中彻底不可显示（`1a17b7e4`）
1. **现状断链**：
   - 在 `gpui` 分支中，为遵守 ADR-0025「禁止客户端直接发起远端图片请求」，`ShareBadgeModal` 与 `MarkdownView`（README / Changelog / 广场讨论）的所有图片均经 `AssetImageCache` → `DetailFacade::fetch_or_cache_asset` → `yezi-core/src/github/asset_fetch.rs` 获取本地路径。
   - 然而 `crates/yezi-core/src/github/asset_fetch.rs` 仍保留旧逻辑：`should_cache_asset` 对 `shields.io` / `shields` / `camo` / `badge` / `workflow` 直接返回 `false`（`Err("asset-not-cacheable")`）。
   - 结果导致在 GPUI 中：**`ShareBadgeModal` 永远无法加载真实 `shields.io` 预览图**（恒退回仿制胶囊），**所有 README 和讨论区里的 GitHub/Shields/CI 动态徽章全部加载失败呈透明占位**！
2. **Tauri vs GPUI 适配差异**：
   - `main` 的 `1a17b7e4` 是面向 WebView（`data:image/...;base64,...` + `tauri.conf.json` CSP）；
   - `gpui` 无 WebView（CSP 部分为 N/A，已有 Rust 静态守卫禁止远端 `img()` URL 与 `reqwest`），而 `gpui::img()` 要求本地文件路径 `PathBuf`（`is_local_image_path` 明确拒绝 `data:` 与 `http(s)://`）。
   - 因此 `yezi-core` 需采用 **GPUI 原生短时临时代理目录**（`<data_dir>/cache/assets-dynamic/`）：由内存 `DynamicAssetCache` 严格管控 **5 分钟 TTL、256 条 / 8 MiB 上限、单飞去重**，**绝不写入 `asset_cache` SQLite 表、绝不写入 30 天 `cache/assets/` 持久池**，过期/淘汰/启动时清理对应临时文件，同时对外保持 `fetch_or_cache_asset -> PathBuf` 强类型契约不变。

---

## 2. 工单拆解与依赖

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [`yezi-core` README 世代缓存、TTL=0 旁路、OAuth 清理与并发写回防护](./issues/01-core-readme-cache-epochs-ttl-and-oauth-purge.md) | — | `ready-for-agent` |
| `02` | [`yezi-gpui` 应用详情弹窗强制刷新与 README 变体协同防竞态](./issues/02-gpui-detail-modal-readme-refresh-sync.md) | `01` | `ready-for-agent` |
| `03` | [`yezi-core` 动态徽章短时代理（5 分钟 TTL、有界临时缓存、不入库）](./issues/03-core-dynamic-badge-ephemeral-proxy.md) | — | `ready-for-agent` |
| `04` | [`yezi-gpui` `AssetImageCache` 动态短缓存过期与 `ShareBadgeModal` / `MarkdownView` 回归验证](./issues/04-gpui-asset-cache-dynamic-ttl-and-share-badge-preview.md) | `03` | `ready-for-agent` |

---

## 3. 整体验收标准

- 详情页点击「刷新」后，主 README 与多语言 README 变体均穿透缓存获取最新远端内容，无旧结果回流覆盖，TTL=0 时零缓存残留，OAuth 登出/401 后立即清空内存 README 备忘；
- `ShareBadgeModal` 真实渲染经 Rust 代理的 `shields.io` 徽章（离线时优雅回退本地仿制徽章），README / 广场讨论中的 `shields` / `camo` / `badge` / `workflow` 徽章可正常展示且不污染 `asset_cache` SQLite 表或 30 天持久缓存目录；
- `docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md` 与 `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings` 全部对齐通过。
