# Issue 04: 共享 UI 原语与原生无 base64 图标管线

Status: done
Blocked by: 02, 03

## Summary

实现全部跨视图复用的 GPUI UI 基础原语，严格固化 `docs/count-display.md`（唯一 `CountBadge` / `CountLabel`）与 `docs/notifications.md`（全局 Toast / 行内 `InlineNotice` / 持续 `StatusBanner` / `InlineConfirmButton`），同时构建原生 `IconStore`、`AppIcon` 与 `CachedAvatar`，以磁盘本地路径直连 GPUI 图像解码器替代 WebView base64 `data:` URI，完整保留 L1–L5 单调优先级、四路 `IconLane` 世代门控与 ADR-0025 零直连红线。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/components/mod.rs`
  - `crates/yezi-gpui/src/components/count_badge.rs`（`CountBadge`、`CountLabel`、`format_count`）
  - `crates/yezi-gpui/src/components/status_tag.rs`（`StatusTag`、`VerifiedBadge`、`StarTag`）
  - `crates/yezi-gpui/src/components/feedback.rs`（`ToastStore`、`ToastLayer`、`InlineNotice`、`StatusBanner`、`InlineConfirmButton`）
  - `crates/yezi-gpui/src/components/segmented.rs`（`SegmentedControl`）
  - `crates/yezi-gpui/src/components/empty_state.rs`（`EmptyState`、`FilterEmptyState`）
  - `crates/yezi-gpui/src/components/flyout_menu.rs`（封装 `gpui-component` PopoverMenu / ContextMenu）
  - `crates/yezi-gpui/src/components/app_icon.rs`（`AppIcon`、`AppIconFrame`、`CachedAvatar`）
  - `crates/yezi-gpui/src/stores/icon_store.rs`（原生 `IconStore` 与 `AssetImageCache`）
- Do not modify:
  - `crates/yezi-core/**`（缺口以附加式 API + 单测补齐）

## Implementation Details

1. **数量角标与状态标记（`docs/count-display.md` 精确像素还原）**：
   - `CountBadge`：18px 高、最小 18px 宽、左右 5px 内边距、`radius_xs` (4px)、底色 `bg_hover`、1px `border_subtle`、文字 `text_tertiary`、`font_xs`、字重 500、`tabular-nums`；`active=true` 切 `brand_subtle` 底 + `border_nav_active` + `text_primary`；`hide_zero=true` 且 `value == 0` 时不渲染；`value > 999` 显示 `"999+"`；
   - `CountLabel`：图标 + 文本 + 6px 间距 + `CountBadge` 统一封装，供全站 Tab 与分段项复用；
   - `StatusTag`：文字型中性状态标记（已归档/本地收录/已提交/已锁定/置顶赞助），与 `CountBadge` 同族视觉但不承载数字；
   - `VerifiedBadge`：官方已验证蓝标优先；未验证且为本地库行（`source == "local"`）叠加 `verified_local_amber` 橘黄徽标（对应 `verified-badge-local`）；
   - `StarTag`：星数紧凑格式化（`1.2k` / `12.4k`）+ 单色或语义星标点缀。
2. **五态反馈原语（`docs/notifications.md` 精确生命周期）**：
   - `ToastStore`（GPUI `Entity`）与右下角 `ToastLayer` 浮层：正文恒用 `text_primary`，左侧 20px 语义图标徽章着色；自动消失时长严格对齐 `success=3800ms`、`info=3800ms`、`warning=4500ms`、`error=5000ms`；支持手动点击关闭与同类消息去重防刷屏；
   - `InlineNotice`：用于设置行、表单与弹窗页脚；`success`/`info` 支持可选定时自动消失，`warning`/`error` **持久保留**直至手动清除或重操作；支持右侧附带 action 链接/按钮；
   - `StatusBanner`：页面/卡片内持续性降级/离线/限流横幅（语义底色 + 细描边 + 右侧操作按钮）；
   - `InlineConfirmButton`：二次确认原地切换态按钮（首次点击切为「确认操作？」，超时或失焦自动复位，避免为普通删除弹阻塞弹窗）。
3. **原生 `IconStore` 与零直连图片渲染（ADR-0015 & ADR-0025）**：
   - `IconStore`（GPUI `Entity`）完整承接 `gpui-baseline:src/services/iconStore.ts` 的核心状态机并大幅瘦身：
     - 维护 `id_lower -> IconEntry { path: Option<PathBuf>, level: u8, is_explicit_badge: bool }`；
     - 实现 `admit_icon_hit(payload, gate)`：严格执行 `compare_icon_priority(a, b)`（L5 显式徽章 rank 0 最高，其次 L1 < L2 < L3 < L4）与 `force=true` 手动轮换覆盖；按通道门控（`search` 比对 `current_search_id`，`trend` 比对 `(board, gen)`，`starred` / `launchpad` 按各自世代）；
     - 收到尚无本地文件的图标请求时，通过防重队列调用 `yezi-core` `icons().get_or_fetch_icon` 落盘，完成后以本地 `PathBuf` 更新并 `cx.notify()`；
     - `AssetImageCache` 针对头像（`CachedAvatar`）与 README/讨论插图调用 `yezi-core` `detail().fetch_or_cache_asset`，内存 LRU 缓存 `url -> PathBuf`；
     - 图标文件被 core LRU 淘汰后 GPUI 解码失败时，清除条目并重新请求一次（不循环重试）。
   - `AppIcon` / `CachedAvatar`：仅接受本地 `PathBuf` 或内置 `YeziIcon` 交给 `gpui::img(path)` 渲染，**绝不向 `gpui::img()` 传入 `http://` / `https://` URL**，缺失或解码失败时回退首字母圆角徽章（`get_initials(name)` + `icon_bg` 低饱和底色）。

## Acceptance Criteria

- [x] 单元测试覆盖：`format_count`（0 / 999 / 1000 -> `999+`）、`CountBadge` `hide_zero` 逻辑、`ToastStore` 四档 `NoticeTone` 超时时长、`InlineNotice` warning/error 持久保留、`IconStore` L1–L5 优先级单调性 + L5 强制轮换 + 四路世代门控丢弃旧批次。
- [x] 新增静态源码守卫测试：确认 `crates/yezi-gpui/src/` 中不存在向 `img(` 传外部 `http(s)://` 字符串的调用，且未给 GPUI 应用配置 HTTP 客户端（双重保障 ADR-0025）。
- [x] 静态守卫测试（取代基线 `countDisplay.test.ts` 的组件侧检查）：除 `components/count_badge.rs` 外不出现自绘计数徽标，文案拼接不出现 `format!("{} ({})", ..)` 式括号计数。
- [x] `cargo test -p yezi-gpui` 全部通过。

## Comments

- Implemented shared UI primitives under `crates/yezi-gpui/src/components/{mod.rs, count_badge.rs, status_tag.rs, feedback.rs, segmented.rs, empty_state.rs, flyout_menu.rs, app_icon.rs}` and native path-based icon pipeline under `crates/yezi-gpui/src/stores/{mod.rs, icon_store.rs}`, exposed via `crates/yezi-gpui/src/main.rs`.
- `CountBadge`, `CountLabel`, `StatusTag`, `VerifiedBadge`, `StarTag`, `ToastStore`/`ToastLayer`, `FeedbackState`/`InlineNotice`, `StatusBanner`, `InlineConfirmButton`, `SegmentedControl`, `EmptyState`/`FilterEmptyState`, `FlyoutMenu`/`FlyoutPopover`/`FlyoutContextMenuExt`, `IconStore`, `AssetImageCache`, `AppIcon`/`AppIconFrame`/`CachedAvatar` all follow Linear D4 palette/typography/radii tokens (`YeziTheme`) without hardcoded colors.
- Verified `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` pass cleanly.
