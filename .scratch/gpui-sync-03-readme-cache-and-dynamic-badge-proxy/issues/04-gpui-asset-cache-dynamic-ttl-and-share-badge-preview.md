# Issue 04: `yezi-gpui` `AssetImageCache` 动态短缓存过期与 `ShareBadgeModal` / `MarkdownView` 回归验证

Status: resolved
Blocked by: 03

## Summary

让 `yezi-gpui` 的 `AssetImageCache` 与后端动态徽章 5 分钟 TTL 协同（避免动态徽章被前端内存 LRU 无限期钉住或在临时文件淘汰后持有悬空路径），并补充 `ShareBadgeModal` 与 `MarkdownView` 渲染代理动态徽章的回归测试。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/stores/icon_store.rs`
  - `crates/yezi-gpui/src/modals/share_badge.rs`
  - `crates/yezi-gpui/src/components/markdown_view.rs`（如有动态徽章解析或图片渲染细节需适配）
- Do not modify:
  - `crates/yezi-core/**`

## Implementation Details

1. **`AssetImageCache` 动态 URL 短 TTL 管理（`stores/icon_store.rs`）**：
   - 与后端 `asset_fetch::is_dynamic_asset_url` 保持同口径判断（`shields.io` / `shields` / `camo` / `badge` / `workflow`，建议直接复用 `yezi_core::github::asset_fetch::is_dynamic_asset_url` 避免双写漂移）。
   - 对动态 URL 条目在 `AssetImageCache` 中附带与后端一致的 5 分钟过期时间戳（或记录 `expires_at: Option<Instant>`）：
     - `peek_cached` / `get_cached` / `should_request_cached` 遇到已过期的动态条目或磁盘文件已被清理时视为未命中并移除旧项，重新经 `core.detail().fetch_or_cache_asset` 刷新；
     - 非动态资产保持原有 LRU 语义不变。
   - 保持 `is_local_image_path` 铁律与 `static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 静态守卫 100% 通过。
2. **`ShareBadgeModal` 预览验证（`modals/share_badge.rs`）**：
   - 验证 `ShareBadgeModal` 构造及切换风格（暗色/亮色）时经 `AssetImageCache::ensure_cached(&artifacts.shields_badge_url, None, cx)` 获取本地路径并渲染真实徽章图片；
   - 未就绪、离线或后端返回错误时保持渲染本地仿制徽章，且切换链接目标/风格不误弹全局 Toast。
3. **`MarkdownView` 动态徽章验证（`components/markdown_view.rs`）**：
   - 验证 README 与广场讨论中的 `shields.io` / `camo` / GitHub Actions workflow 徽章图片正常走 `AssetImageCache` 获取本地路径，绝不直连外网。

## Acceptance Criteria

- [x] `AssetImageCache` 单元测试覆盖：动态 URL 过期后自动失效重拉、非动态 URL 仍走长驻 LRU、本地文件缺失自动失效；
- [x] `ShareBadgeModal` 测试覆盖：缓存命中本地路径时渲染图片预览、未命中或失败时渲染本地仿制徽章；
- [x] `static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 与 `cargo test -p yezi-gpui` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `e831cd9`, `84149df`.
