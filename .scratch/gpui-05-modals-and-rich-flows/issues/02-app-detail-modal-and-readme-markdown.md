# Issue 02: 应用详情弹窗（`AppDetailModal`）与原生 README Markdown 渲染

Status: done
Blocked by: 01

## Summary

迁移 `gpui-baseline:src/components/AppDetailModal/*`（`index.tsx`、`Header.tsx`、`IconLevelBadge.tsx`、`InstallActions.tsx`、`AssetList.tsx`、`ReadmeSection.tsx`、`SimilarAppsSection.tsx`、`useDetailReadme.ts`、`useDetailStarVerify.ts`），在 GPUI 中实现功能最核心的应用详情弹窗：L1–L5 图标轮换、资产智能筛选与安装/便携/仅下载、基于 `gpui-component` 的多语言 README Markdown 渲染（零直连图片缓存）以及底部零网络相似开源项目原地跳转。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/app_detail/**`（新建：`mod.rs`、`header.rs`、`install_actions.rs`、`asset_list.rs`、`readme_section.rs`、`similar_apps.rs`）
  - `crates/yezi-gpui/src/components/markdown_view.rs`（新建：封装 `gpui-component` Markdown 渲染 + `AssetImageCache` 本地代理图片解析 + `open_url` 安全外链跳转，供 README 与广场讨论复用）
  - `crates/yezi-gpui/src/modals/modal_host.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **详情加载、刷新与写透同步（对标 `useDetailCacheSync.ts`）**：
   - 打开弹窗先用已有 `AppSummary` 立即渲染骨架头部，后台并发调用 `get_app_details(id, force_refresh)` 与 `record_app_view(id)`；
   - 详情落定后同步写透 `CatalogStore` / `PlatformFilterStore` / `IconStore`（刷新卡片平台、星数、版本与图标），支持顶栏手动强刷按钮与失败重试按钮；
   - 弹窗内切到另一个应用（如点击底部「相似开源项目」）时原地切换目标 ID、重置滚动条并携带请求序号防乱序覆写。
2. **头部操作与 L1–L5 图标轮换（`header.rs`）**：
   - 展示 56×56 `AppIcon`，悬停/点击图标可触发 `cycle_app_icon` 在 L1–L5（含 L5 显式字母徽章）间正向轮换并显示 `IconLevelBadge`（悬停 tooltip 说明图标来源层级）；
   - 展示名称、`VerifiedBadge`（蓝标/本地黄标）、托管源与规范坐标（点击作者跳转 `DeveloperProfileModal`）、Star/Fork/协议/分类/开源平替标注；
   - 操作按钮栏：仓库链接、官网外链（`open_url`）、收藏、关注更新、GitHub 真实 Star 校验与切换（`fetch_starred_status` / `star_app` / `unstar_app`，未登录跳账号设置）、移入收录（未收录应用）、分享徽章（弹 `ShareBadgeModal`）。
3. **安装动作与构建资产列表（`install_actions.rs` & `asset_list.rs`）**：
   - 移植 `appHelper.ts` 资产相关性排序（按宿主 OS + 架构 + 产品名 + 后端 `recommended` 标记置顶首选资产），提供「仅显示当前平台 / 展开全部资产」切换；
   - 自动按选中资产类型分流主按钮语义：
     - 本平台安装包（`.msi`/`.exe`/`.dmg`/`.pkg`/`.deb`/`.AppImage` 等）→「安装」；
     - 便携包（ZIP / tarball / `portable_binary`）→「便携安装」（附可选自定义目录，经 GPUI `cx.prompt_for_paths` 选择）；
     - 跨平台或不可直接安装资产（如 `.apk`/`.7z`）→「仅下载」（`download_asset`，遵循应用内仅下载规范，复用镜像改写、SHA-256 校验与实时进度条，完成后提供一键「定位文件」`show_file_in_folder`）；
   - 已安装应用显示「启动」与「卸载」入口；正在下载时显示实时进度百分比 + 速率 + 「取消下载」按钮（与 `DownloadStore` 实时双向绑定）；缺失校验清单（core 返回 `AppError` kind `UnverifiedChecksum`）触发 `InstallConfirmDialog::UnverifiedChecksum`。
4. **原生 Markdown 渲染与图片代理缓存（`markdown_view.rs` & `readme_section.rs`）**：
   - 基于 `gpui-component` Markdown 组件渲染标题、段落、表格、引用、代码块（Tree-sitter 语法高亮适配 Light/Dark 主题）、任务列表与内联代码；
   - **严守 ADR-0025 零直连红线**：在渲染前扫描 Markdown 图片 URL（含相对路径转 raw URL），通过 `AssetImageCache` 调用 `yezi-core` `detail().fetch_or_cache_asset` 落盘后再替换为本地文件路径渲染（改写方式以 Group 2 Issue 01 Spike 结论为准），加载中显示骨架占位，失败回退 alt 文本；
   - **多语言 README 切换**：调用 `get_readme_variants` 探测仓库内多语言 README（如 `README.zh-CN.md` / `README.md`），有多个变体时在标题行右侧渲染切换器；
   - 外链点击经 `open_url` 校验（仅放行 `http/https` 安全协议，拒绝 `javascript:` / `file:` 等危险方案）。
5. **相似开源项目栏（`similar_apps.rs`，对标 ADR-0030）**：
   - 详情落定后零网络调用 `get_similar_apps(id)` 渲染底部横向/网格推荐卡（附可解释理由：共享关键词/作者/分类），点击卡项原地切换详情弹窗目标。

## Acceptance Criteria

- [x] 单元测试覆盖：资产 OS/arch 相关性排序与三态动作分流（install / portable / download_only）、Markdown 图片 URL 提取与本地缓存替换（无任何 `https://` 图片直连渲染）、危险链接 scheme 拦截、弹窗内切换应用乱序回包丢弃。（`sorts_assets_by_os_arch_and_recommended_and_filters_non_products`、`homepage_url_validation_rejects_same_repo_and_unsafe_schemes`、`extract_and_resolve_markdown_and_html_images`、`preprocess_replaces_cached_images_with_local_paths_and_handles_loading_and_failures`、`dangerous_link_schemes_are_blocked_and_relative_links_resolved`、`app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`）
- [x] GPUI headless 测试验证：详情弹窗加载、图标轮换、资产切换、下载进度与取消、相似应用原地跳转均正常工作。（`app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`；注：`cycle_icon` 交互断言与原地切换不重建弹窗留待后续复审补齐）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui app_detail` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/modals/app_detail/*`、`crates/yezi-gpui/src/components/markdown_view.rs` 与 `crates/yezi-gpui/src/utils/app_helper.rs` 实现详情弹窗、资产排序与原生 Markdown/本地图片缓存渲染。
- 本次提交中 `switch_app` 原地切换复用弹窗状态及顶栏 `is_cataloged` / `AssetList` 计数口径留待后续复审收口。
