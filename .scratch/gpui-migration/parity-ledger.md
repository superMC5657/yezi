# YeZi GPUI 迁移对照账本（Parity Ledger）

> 基线提交：`3ce119d`（`3ce119d974c8e5186671e8b093c3aa3cc1c44a5a`，`gpui` 分支自 `main` 分叉处）。仓库未打 `gpui-baseline` 标签，所有「对标 `src/...`」均用 `git show 3ce119d:src/...` 查看。
> 说明：`main` 的纯文档提交 `b982078` 后续被合入 `gpui`，因此 `git merge-base main gpui` 为 `b982078`；它不改动 `src/` / `src-tauri/`，不影响本账本的基线统计。账本零 `todo` 行。
> 口径备注：`builtin-alternatives.json` 未进入纯重命名提交 `53b3281`，由其后的 `8bb3297` 迁入 `crates/yezi-core/src/github/`（`git log --follow` 需从该提交续接）；后端事件 `download-progress` 落为 `CoreEvent::DownloadProgress(DownloadProgressPayload)`（载荷沿用基线 Tauri 事件的结构体名，规格中的 `DownloadProgressEvent` 未单独建类型）。

---

## 1. 基线统计快照（`3ce119d`）

| 指标 | 实测值 | 统计范围 |
|---|---|---|
| Rust 测试行数 | `1002` | `rg -n "#\[(tokio::)?test\]" src-tauri/` |
| Tauri 命令数 | `111` | `rg -n "#\[tauri::command" src-tauri/`（`commands/*.rs` + `z_log.rs`） |
| 前端源码文件（非测试） | `238` | `src/` 下除 `*.test.ts(x)` 外全部文件 |
| 前端测试文件 | `158` | `src/**/*.test.ts(x)` |

---

## 2. 路径重命名映射表（Pure Rename）

用于 `git log --follow` 与 `git merge main` 重命名追踪：

| `3ce119d` 路径 | 目标路径 | 说明 |
|---|---|---|
| `src-tauri/src/**` | `crates/yezi-core/src/**` | 核心业务源码整体迁入 `yezi-core` |
| `src-tauri/src/commands/**` | `crates/yezi-core/src/services/**` | 命令层转为无 Tauri 服务门面 |
| `src-tauri/tests/**` | `crates/yezi-core/tests/**` | Rust 集成测试与测试夹具 |
| `tests/fixtures/draft-validation-cases.json` | `crates/yezi-core/tests/fixtures/draft-validation-cases.json` | 由 `db/custom_apps_tests.rs` 引用；TS 消费者 `PendingView.validationParity.test.ts` 已记录在 §5 |
| `src-tauri/config.toml` | `config.toml` | 统一配置中枢 SSOT（ADR-0034）迁至仓库根 |
| `src/data/builtin-alternatives.json` | `crates/yezi-core/src/github/builtin-alternatives.json` | 内置开源平替字典（由 `github/alternatives.rs` `include_str!` 嵌入） |
| `src/locales/**` | `crates/yezi-gpui/locales/**` | 双语 i18n 文案 JSON（`en-US.json` / `zh-CN.json`） |
| `src-tauri/icons/**` | `packaging/icons/**` | 打包用图标资源 |
| `src-tauri/nsis/installer.nsi` | `packaging/windows/installer.nsi` | Windows NSIS 安装器模板 |
| `app-icon.svg`, `app-icon-small.svg` | `packaging/icons/source/` | 品牌矢量源 SVG |

已删除的 Web / Tauri / Node / Demo 文件清单：
- `src/`（除已迁往 `crates/yezi-gpui/locales/` 的 `src/locales/`）
- `src-tauri/`（除已迁出的 `src/`, `tests/`, `config.toml`, `icons/`, `nsis/installer.nsi`；删除 `Cargo.toml`, `Cargo.lock`, `build.rs`, `tauri.conf.json`, `capabilities/`）
- `tests/`（唯一文件 `tests/fixtures/draft-validation-cases.json` 已迁往 `crates/yezi-core/tests/fixtures/`）
- `index.html`, `vite.config.ts`, `vite.demo.config.ts`, `vitest.config.ts`, `tsconfig.json`, `package.json`, `pnpm-lock.yaml`, `pnpm-workspace.yaml`
- `scripts/`（`build-latest-json.mjs`, `bump-version.mjs`, `gen-app-icon.mjs`, `release.mjs`）
- `.github/workflows/deploy-demo.yml`, `.github/workflows/release-tauri.yml`

---

## 3. Tauri 配置快照（抄自 `3ce119d:src-tauri/tauri.conf.json`）

供 Group 1 Issue 05（纯 Rust 自更新）与 Group 6（`xtask` 打包与通道切换）对照：

| 配置项 | 值 |
|---|---|
| `productName` | `"YeZi"` |
| `version` | `"0.2.4"` |
| `identifier` | `"com.yezi.app"` |
| `app.windows[0].label` | `"main"` |
| `app.windows[0].title` | `"YeZi"` |
| `app.windows[0].width` / `height` | `1280` / `860` |
| `app.windows[0].minWidth` / `minHeight` | `1120` / `720` |
| `app.windows[0].resizable` | `true` |
| `app.windows[0].decorations` | `false` |
| `app.windows[0].transparent` | `false` |
| `bundle.targets` | `["nsis"]` |
| `bundle.createUpdaterArtifacts` | `true` |
| `bundle.windows.nsis.template` | `"./nsis/installer.nsi"` |
| `bundle.windows.nsis.installMode` | `"currentUser"` |
| `bundle.windows.nsis.languages` | `["English", "SimpChinese"]` |
| `plugins.updater.pubkey` | `"dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDUyRUJERDNDQTE5RTU0RkMKUldUOFZKNmhQTjNyVWt3WjJxRnJleU9HbjlURHR6bDJ5WlpVY0RLamxveGYvRDF0NHBjQmRna1gK"` |
| `plugins.updater.endpoints[0]` | `"https://gh-proxy.com/https://github.com/superMC5657/yezi/releases/latest/download/latest-cn.json"` |
| `plugins.updater.endpoints[1]` | `"https://github.com/superMC5657/yezi/releases/latest/download/latest.json"` |

---

## 4. 视图 / 组件 / Hook / 服务 / 工具账本（238 个基线文件）

| # | `3ce119d` 路径 | 目标 Group / Issue | 目标 Rust 模块 / 处理方式 | 对标 SHA | 状态 |
|---|---|---|---|---|---|
| 1 | `src/@types/i18next.d.ts` | Group 2 Issue 03 | `crates/yezi-gpui/src/i18n.rs`（强类型键替代 TS 声明） | `3ce119d` | done |
| 2 | `src/App.tsx` | Group 2 Issue 01 / 06 | `crates/yezi-gpui/src/shell/main_shell.rs`（`MainShellView`）+ `window.rs` + `main.rs` | `3ce119d` | done |
| 3 | `src/main.tsx` | Group 2 Issue 01 | `crates/yezi-gpui/src/main.rs` | `3ce119d` | done |
| 4 | `src/vite-env.d.ts` | 不迁移 | Vite 构建声明，纯 Rust 无对应物 | `3ce119d` | retired |
| 5 | `src/types/index.ts` | Group 1 / Group 2 Issue 05 | `crates/yezi-core/src/models.rs` + `crates/yezi-gpui/src/stores/{navigation,library_store,download_store}.rs`（含 `InstallMode` / `InstallScope`、`ReadmeVariantsResponse`、`AffinityProfileSummary.interest_seeds`） | `75eb5895` | done |
| 6 | `src/i18n.ts` | Group 2 Issue 03 | `crates/yezi-gpui/src/i18n.rs` | `3ce119d` | done |
| 7 | `src/locales/en-US.json` | Group 1 Issue 01 / Group 2 Issue 03 | `crates/yezi-gpui/locales/en-US.json` | `75eb5895` | done |
| 8 | `src/locales/zh-CN.json` | Group 1 Issue 01 / Group 2 Issue 03 | `crates/yezi-gpui/locales/zh-CN.json` | `75eb5895` | done |
| 9 | `src/useAppSettings.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/library_store.rs`（`AppSettings`）+ `app_store.rs` | `3ce119d` | done |
| 10 | `src/useToasts.ts` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`ToastStore`） | `3ce119d` | done |
| 11 | `src/app/AppContext.tsx` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/app_store.rs`（`AppStore`） | `3ce119d` | done |
| 12 | `src/app/InstallConfirmDialog.tsx` | Group 5 Issue 01 | `crates/yezi-gpui/src/modals/install_confirm.rs` | `3ce119d` | done |
| 13 | `src/app/favoritesUncataloged.ts` | Group 4 Issue 02 | `crates/yezi-gpui/src/views/favorites/uncataloged_join.rs` | `3ce119d` | done |
| 14 | `src/app/selectors.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/selectors.rs` | `3ce119d` | done |
| 15 | `src/app/selectorsCatalog.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/selectors.rs` | `3ce119d` | done |
| 16 | `src/app/selectorsPlatform.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/selectors.rs` | `3ce119d` | done |
| 17 | `src/app/hooks/mountCtx.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/app_store.rs`（`CoreEventSubscription` 与 `WeakEntity` 生命周期） | `3ce119d` | done |
| 18 | `src/app/hooks/useAppSubscriptions.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/app_store.rs` + `app_event.rs` | `3ce119d` | done |
| 19 | `src/app/hooks/useCatalogLists.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/catalog_store.rs` | `3ce119d` | done |
| 20 | `src/app/hooks/useCustomApps.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/` + `stores/library_store.rs` + `stores/app_store.rs` | `3ce119d` | done |
| 21 | `src/app/hooks/useCustomScanDirs.ts` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/storage.rs` | `3ce119d` | done |
| 22 | `src/app/hooks/useDeepLink.ts` | Group 5 Issue 06 | `crates/yezi-gpui/src/{deeplink_router.rs,single_instance.rs,main.rs}` | `3ce119d` | done |
| 23 | `src/app/hooks/useDetailCacheSync.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/app_store.rs` + `repo_enrich_cache.rs`（含刷新世代门控与详情缓存同步） | `75eb5895` | done |
| 24 | `src/app/hooks/useDownloadTasks.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/download_store.rs` | `3ce119d` | done |
| 25 | `src/app/hooks/useInstallState.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/app_store/install.rs` + `download_store.rs`（强类型 `InstallMode`） | `75eb5895` | done |
| 26 | `src/app/hooks/useMoveInToDraft.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/stores/app_store.rs` + `crates/yezi-gpui/src/views/pending/` | `3ce119d` | done |
| 27 | `src/app/hooks/useMyAppsState.ts` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/mod.rs` + `manage_model.rs` | `3ce119d` | done |
| 28 | `src/app/hooks/usePlatformBackfill.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/platform_filter.rs` + `app_store.rs` | `3ce119d` | done |
| 29 | `src/app/hooks/usePlatformFilter.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/platform_filter.rs` | `3ce119d` | done |
| 30 | `src/app/hooks/useReportPlatformCounts.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/platform_filter.rs` + `app_store.rs` | `3ce119d` | done |
| 31 | `src/app/hooks/useSearchState.ts` | Group 3 Issue 02 | `crates/yezi-gpui/src/views/search/search_controller.rs` + `stores/search_store.rs` | `3ce119d` | done |
| 32 | `src/app/hooks/useUpdatesState.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/library_store.rs` + `app_store/install.rs`（更新恒传 `InstallMode::Update`） | `75eb5895` | done |
| 33 | `src/app/hooks/useViewScrollMemory.ts` | Group 2 Issue 06 | `crates/yezi-gpui/src/stores/navigation.rs`（`NavigationStore::scroll_offsets`）+ `views/view_shell.rs` | `3ce119d` | done |
| 34 | `src/app/hooks/useWatchState.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/library_store.rs` + `app_store.rs` | `3ce119d` | done |
| 35 | `src/components/AffinityPrivacyRow.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/affinity_privacy.rs` + `affinity_interests_row.rs` + `components/interest_chips.rs` | `75eb5895` | done |
| 36 | `src/components/AppCard.tsx` | Group 2 Issue 06 | `crates/yezi-gpui/src/components/app_card.rs`（`AppCard` / `AppRowList` / `FeaturedCardGrid`） | `3ce119d` | done |
| 37 | `src/components/AppDetailModal/AssetList.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/asset_list.rs` | `3ce119d` | done |
| 38 | `src/components/AppDetailModal/Header.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/header.rs` | `3ce119d` | done |
| 39 | `src/components/AppDetailModal/IconLevelBadge.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/header.rs`（L1–L5 循环徽标） | `3ce119d` | done |
| 40 | `src/components/AppDetailModal/InstallActions.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/install_actions.rs` | `3ce119d` | done |
| 41 | `src/components/AppDetailModal/ReadmeSection.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/readme_section.rs` + `components/markdown_view.rs` | `75eb5895` | done |
| 42 | `src/components/AppDetailModal/SimilarAppsSection.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/similar_apps.rs` | `3ce119d` | done |
| 43 | `src/components/AppDetailModal/index.tsx` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/mod.rs` | `3ce119d` | done |
| 44 | `src/components/AppDetailModal/useDetailReadme.ts` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/readme_section.rs` + `mod.rs`（含缓存世代与刷新竞态保护） | `75eb5895` | done |
| 45 | `src/components/AppDetailModal/useDetailStarVerify.ts` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/header.rs` + `mod.rs` | `3ce119d` | done |
| 46 | `src/components/AppIcon.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/app_icon.rs` | `3ce119d` | done |
| 47 | `src/components/AppIconFrame.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/app_icon.rs` | `3ce119d` | done |
| 48 | `src/components/AppImportModal.tsx` | Group 5 Issue 04 | `crates/yezi-gpui/src/modals/app_import.rs` | `3ce119d` | done |
| 49 | `src/components/BrandLogo.tsx` | Group 2 Issue 03 | `crates/yezi-gpui/src/assets.rs` + `assets/icons/brand/yezi-sprout.svg` | `3ce119d` | done |
| 50 | `src/components/CachedAvatar.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/app_icon.rs`（`CachedAvatar`） | `3ce119d` | done |
| 51 | `src/components/ClientUpdateRow.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/client_update_row.rs` | `3ce119d` | done |
| 52 | `src/components/CollectionPreviewModal.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/collection_preview.rs` | `3ce119d` | done |
| 53 | `src/components/CollectionShareModal.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/collection_share.rs` | `3ce119d` | done |
| 54 | `src/components/CountBadge.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/count_badge.rs` | `3ce119d` | done |
| 55 | `src/components/DataBackupRow.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/data_backup.rs` | `3ce119d` | done |
| 56 | `src/components/DeveloperProfileModal/CatalogedAppsGrid.tsx` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/repos_list.rs` | `3ce119d` | done |
| 57 | `src/components/DeveloperProfileModal/ProfileHeader.tsx` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/profile_header.rs` | `3ce119d` | done |
| 58 | `src/components/DeveloperProfileModal/PublicReposList.tsx` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/repos_list.rs` | `3ce119d` | done |
| 59 | `src/components/DeveloperProfileModal/developerProfileModel.ts` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/model.rs` | `3ce119d` | done |
| 60 | `src/components/DeveloperProfileModal/index.tsx` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/mod.rs` | `3ce119d` | done |
| 61 | `src/components/EmptyState.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/empty_state.rs` | `3ce119d` | done |
| 62 | `src/components/ErrorBoundary.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`StatusBanner`）+ `yezi_core::z_log::install_panic_hook` | `3ce119d` | done |
| 63 | `src/components/FeedbackMenu.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/feedback_menu.rs` | `3ce119d` | done |
| 64 | `src/components/FlyoutMenu.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/flyout_menu.rs` | `3ce119d` | done |
| 65 | `src/components/InlineConfirmButton.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`InlineConfirmButton`） | `3ce119d` | done |
| 66 | `src/components/InlineNotice.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`InlineNotice`） | `3ce119d` | done |
| 67 | `src/components/InstallActionButton.tsx` | Group 2 Issue 04 / 06 | `crates/yezi-gpui/src/components/app_card.rs`（`InstallActionButton`） | `3ce119d` | done |
| 68 | `src/components/ModalShell.tsx` | Group 5 Issue 01 | `crates/yezi-gpui/src/modals/{modal_host.rs,modal_shell.rs}` | `3ce119d` | done |
| 69 | `src/components/NoticeIcon.tsx` | Group 2 Issue 03 | `crates/yezi-gpui/src/assets.rs`（`YeziIcon` 语义图标） | `3ce119d` | done |
| 70 | `src/components/OAuthAccountCard.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/oauth_account_card.rs` | `3ce119d` | done |
| 71 | `src/components/ResizeHandles.tsx` | Group 2 Issue 01 | `crates/yezi-gpui/src/shell/titlebar.rs` + `window.rs`（GPUI 原生边缘缩放） | `3ce119d` | done |
| 72 | `src/components/RulesManagerModal.tsx` | Group 5 Issue 04 | `crates/yezi-gpui/src/modals/rules_manager.rs` | `3ce119d` | done |
| 73 | `src/components/SegmentedControl.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/segmented.rs` | `3ce119d` | done |
| 74 | `src/components/ShareBadgeModal.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/share_badge.rs`（动态徽章预览经 `AssetImageCache` / Rust 短时代理） | `75eb5895` | done |
| 75 | `src/components/Sidebar.tsx` | Group 2 Issue 06 | `crates/yezi-gpui/src/shell/sidebar.rs` | `3ce119d` | done |
| 76 | `src/components/StarTag.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/status_tag.rs`（`StarTag`） | `3ce119d` | done |
| 77 | `src/components/StatusBanner.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`StatusBanner`） | `3ce119d` | done |
| 78 | `src/components/TitleBar.tsx` | Group 2 Issue 06 | `crates/yezi-gpui/src/shell/titlebar.rs` | `3ce119d` | done |
| 79 | `src/components/Toast.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`ToastLayer`） | `3ce119d` | done |
| 80 | `src/components/VerifiedBadge.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/status_tag.rs`（`VerifiedBadge`） | `3ce119d` | done |
| 81 | `src/components/cardDisplay.ts` | Group 2 Issue 06 | `crates/yezi-gpui/src/components/app_card.rs`（`card_description` / `is_placeholder_description`） | `3ce119d` | done |
| 82 | `src/components/icons/PlatformIcons.tsx` | Group 2 Issue 03 | `crates/yezi-gpui/src/assets.rs` + `assets/icons/platforms/*.svg` | `3ce119d` | done |
| 83 | `src/components/moveInState.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/stores/app_store.rs` + `crates/yezi-gpui/src/views/pending/draft_model.rs` | `3ce119d` | done |
| 84 | `src/components/useFeedbackState.ts` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`FeedbackState`） | `3ce119d` | done |
| 85 | `src/components/useModalA11y.ts` | Group 5 Issue 01 | `crates/yezi-gpui/src/modals/modal_host.rs` | `3ce119d` | done |
| 86 | `src/config/projectConfig.ts` | Group 1 / Group 2 Issue 05 | `crates/yezi-core/src/config/mod.rs`（直接读取 `config.toml`，含 500KB 门禁与用户模板） | `75eb5895` | done |
| 87 | `src/data/builtin-alternatives.json` | Group 1 Issue 01 | 迁入 `crates/yezi-core/src/github/builtin-alternatives.json`（由 `alternatives.rs` 嵌入） | `3ce119d` | done |
| 88 | `src/demo/alternatives.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 89 | `src/demo/demoState.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 90 | `src/demo/fixtures.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 91 | `src/demo/handlers/catalog.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 92 | `src/demo/handlers/common.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 93 | `src/demo/handlers/customApps.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 94 | `src/demo/handlers/featured.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 95 | `src/demo/handlers/installer.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 96 | `src/demo/handlers/launchpad.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 97 | `src/demo/handlers/plugins.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 98 | `src/demo/handlers/settings.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 99 | `src/demo/handlers/social.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 100 | `src/demo/seed.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 101 | `src/demo/tauri-mock.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 102 | `src/demo/trendSnapshot.ts` | 不迁移 | Live Demo 与 Tauri mock 已取消 | `3ce119d` | retired |
| 103 | `src/lib/lazyNamed.ts` | 不迁移 | React `lazy()` 包装，纯 Rust 无对应物 | `3ce119d` | retired |
| 104 | `src/lib/motion.ts` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/scale.rs` + `components/`（GPUI 原生微动效参数） | `3ce119d` | done |
| 105 | `src/lib/pendingPrefs.ts` | Group 1 Issue 03 / Group 4 Issue 03 | `crates/yezi-core/src/db/settings.rs`（`ui_prefs`）+ `crates/yezi-gpui/src/views/pending/draft_model.rs` | `3ce119d` | done |
| 106 | `src/lib/platformFilter.ts` | Group 1 Issue 03 / Group 2 Issue 05 | `crates/yezi-gpui/src/stores/platform_filter.rs` + `ui_prefs` | `3ce119d` | done |
| 107 | `src/lib/serializedKeyWriter.ts` | 不迁移 | SQLite `ui_prefs` 事务单写与 GPUI 主线程顺序派发替代浏览器 `localStorage` 串行队列 | `3ce119d` | retired |
| 108 | `src/lib/utf8.ts` | 不迁移 | Rust 原生 UTF-8 字符串切片 | `3ce119d` | retired |
| 109 | `src/lib/z-log.ts` | Group 1 Issue 04 | `crates/yezi-core/src/z_log.rs`（纯 Rust 独立滚动日志，不再经过 WebView 转发） | `3ce119d` | done |
| 110 | `src/services/api.ts` | Group 1 Issue 03 / Group 2 Issue 05 | `crates/yezi-core/src/services/facades.rs`（进程内直接调用） | `75eb5895` | done |
| 111 | `src/services/api/catalog.ts` | Group 1 Issue 03 | `crates/yezi-core/src/services/facades.rs`（`CatalogFacade` / `DetailFacade` / `CustomAppsFacade` / `TrendsFacade`） | `75eb5895` | done |
| 112 | `src/services/api/client.ts` | 不迁移 | Tauri JSON-IPC 客户端已消除 | `3ce119d` | retired |
| 113 | `src/services/api/installer.ts` | Group 1 Issue 03 | `crates/yezi-core/src/services/facades.rs`（`InstallerFacade` / `UpdatesFacade` / `ScannerFacade`，`InstallRequest`） | `75eb5895` | done |
| 114 | `src/services/api/launchpad.ts` | Group 1 Issue 03 | `crates/yezi-core/src/services/facades.rs`（`LaunchpadFacade`） | `3ce119d` | done |
| 115 | `src/services/api/settings.ts` | Group 1 Issue 03 | `crates/yezi-core/src/services/facades.rs`（`SettingsFacade` / `NetworkFacade` / `SystemFacade`） | `3ce119d` | done |
| 116 | `src/services/api/social.ts` | Group 1 Issue 03 | `crates/yezi-core/src/services/facades.rs`（`SocialFacade` / `OAuthFacade` / `ForgeFacade` / `IconsFacade`） | `3ce119d` | done |
| 117 | `src/services/assetCache.ts` | Group 2 Issue 04 | `crates/yezi-gpui/src/stores/icon_store.rs`（`AssetImageCache`，含动态徽章 5 分钟 TTL 过期校验） | `75eb5895` | done |
| 118 | `src/services/custom.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/{mod.rs,draft_form.rs}` + `stores/app_store.rs` | `3ce119d` | done |
| 119 | `src/services/desktop.ts` | 不迁移 | Tauri 桌面桥接，改由 GPUI 与 `yezi-core` 直接调用 | `3ce119d` | retired |
| 120 | `src/services/feed.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/catalog_store.rs` + `yezi_core::services::CatalogFacade` | `3ce119d` | done |
| 121 | `src/services/iconStore.ts` | Group 2 Issue 04 | `crates/yezi-gpui/src/stores/icon_store.rs`（`IconStore`） | `3ce119d` | done |
| 122 | `src/services/iconTone.ts` | 不迁移 | GPUI 路径图标渲染不再使用 CSS 亮度反色滤镜 | `3ce119d` | retired |
| 123 | `src/services/normalizeId.ts` | Group 2 Issue 05 | `crates/yezi-core/src/forge/coord.rs`（`canonical_lookup_id`）+ `crates/yezi-gpui/src/stores/selectors.rs` | `3ce119d` | done |
| 124 | `src/services/recentViewsMask.ts` | Group 1 Issue 03 / Group 2 Issue 05 | `crates/yezi-gpui/src/stores/catalog_store.rs`（`RecentViewsMask` + `ui_prefs`） | `3ce119d` | done |
| 125 | `src/services/repoEnrichCache.ts` | Group 2 Issue 05 / Group 3 Issue 04 | `crates/yezi-gpui/src/stores/repo_enrich_cache.rs` | `3ce119d` | done |
| 126 | `src/services/search/onlineRows.ts` | Group 3 Issue 02 | `crates/yezi-gpui/src/views/search/search_controller.rs` | `3ce119d` | done |
| 127 | `src/services/search/searchListCache.ts` | Group 3 Issue 02 | `crates/yezi-gpui/src/stores/search_store.rs` | `3ce119d` | done |
| 128 | `src/services/starred/starredCache.ts` | Group 4 Issue 02 | `crates/yezi-gpui/src/stores/starred_store.rs` + `views/favorites/starred_feed.rs` | `3ce119d` | done |
| 129 | `src/services/starred/starredMemory.ts` | Group 4 Issue 02 | `crates/yezi-gpui/src/stores/starred_store.rs` | `3ce119d` | done |
| 130 | `src/services/tauriRuntime.ts` | 不迁移 | Tauri 运行时检测已消除 | `3ce119d` | retired |
| 131 | `src/services/trends.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/{mod.rs,trend_session.rs,trend_card.rs}` | `3ce119d` | done |
| 132 | `src/services/trends/board.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 133 | `src/services/trends/boardFetch.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/mod.rs` | `3ce119d` | done |
| 134 | `src/services/trends/boardMirror.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 135 | `src/services/trends/boardSession.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 136 | `src/services/trends/cache.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 137 | `src/services/trends/enrich.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` + `stores/repo_enrich_cache.rs` | `3ce119d` | done |
| 138 | `src/services/visitSeed.ts` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/mod.rs`（`visit_seed`） | `3ce119d` | done |
| 139 | `src/styles/base.css` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/`（字体家族/字重/selection 映射） | `3ce119d` | done |
| 140 | `src/styles/components-app-card.css` | Group 2 Issue 02 / 06 | `crates/yezi-gpui/src/components/app_card.rs` | `3ce119d` | done |
| 141 | `src/styles/components-buttons.css` | Group 2 Issue 02 / 04 | `crates/yezi-gpui/src/theme/` + `gpui-component` 按钮覆写 | `3ce119d` | done |
| 142 | `src/styles/components-categories.css` | Group 3 Issue 03 | `crates/yezi-gpui/src/views/categories.rs` | `3ce119d` | done |
| 143 | `src/styles/components-count-badge.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/count_badge.rs` | `3ce119d` | done |
| 144 | `src/styles/components-developer-profile.css` | Group 5 Issue 03 | `crates/yezi-gpui/src/modals/developer_profile/` | `3ce119d` | done |
| 145 | `src/styles/components-featured.css` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/` | `75eb5895` | done |
| 146 | `src/styles/components-feed.css` | Group 2 Issue 06 | `crates/yezi-gpui/src/components/app_card.rs` + `views/` | `3ce119d` | done |
| 147 | `src/styles/components-feedback.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/{feedback,empty_state}.rs` | `3ce119d` | done |
| 148 | `src/styles/components-flyout.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/flyout_menu.rs` | `3ce119d` | done |
| 149 | `src/styles/components-hero.css` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/hero_banner.rs` | `75eb5895` | done |
| 150 | `src/styles/components-inputs.css` | Group 2 Issue 02 / 04 | `crates/yezi-gpui/src/theme/` + `gpui-component` 输入框覆写 | `3ce119d` | done |
| 151 | `src/styles/components-launchpad.css` | Group 3 Issue 05 | `crates/yezi-gpui/src/views/launchpad/` | `3ce119d` | done |
| 152 | `src/styles/components-list-row.css` | Group 2 Issue 06 | `crates/yezi-gpui/src/components/app_card.rs`（`AppRowList` / `AppCardVariant::CompactRow`） | `3ce119d` | done |
| 153 | `src/styles/components-manage.css` | Group 4 Issue 01 / 02 | `crates/yezi-gpui/src/views/{installed,favorites}/` | `3ce119d` | done |
| 154 | `src/styles/components-modal.css` | Group 5 Issue 01 | `crates/yezi-gpui/src/modals/{modal_host.rs,modal_shell.rs}` | `3ce119d` | done |
| 155 | `src/styles/components-pending.css` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/` | `3ce119d` | done |
| 156 | `src/styles/components-readme.css` | Group 5 Issue 02 | `crates/yezi-gpui/src/modals/app_detail/` + `components/markdown_view.rs` | `3ce119d` | done |
| 157 | `src/styles/components-segmented.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/segmented.rs` | `3ce119d` | done |
| 158 | `src/styles/components-settings.css` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/` | `3ce119d` | done |
| 159 | `src/styles/components-status-tag.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/status_tag.rs` | `3ce119d` | done |
| 160 | `src/styles/components-toast.css` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/feedback.rs`（`ToastLayer`） | `3ce119d` | done |
| 161 | `src/styles/components-trends.css` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/` | `3ce119d` | done |
| 162 | `src/styles/fluent.css` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/`（覆写 `gpui-component` 主题） | `3ce119d` | done |
| 163 | `src/styles/layout-content.css` | Group 2 Issue 06 | `crates/yezi-gpui/src/views/view_shell.rs` | `3ce119d` | done |
| 164 | `src/styles/layout-sidebar.css` | Group 2 Issue 06 | `crates/yezi-gpui/src/shell/sidebar.rs` | `3ce119d` | done |
| 165 | `src/styles/layout-titlebar.css` | Group 2 Issue 06 | `crates/yezi-gpui/src/shell/titlebar.rs` | `3ce119d` | done |
| 166 | `src/styles/tokens.css` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/palette.rs` & `scale.rs` | `3ce119d` | done |
| 167 | `src/styles/tokens.ts` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/palette.rs`（`DEFAULT_ICON_BG`） | `3ce119d` | done |
| 168 | `src/styles/utilities-a11y.css` | Group 2 Issue 02 / Group 5 Issue 01 | `crates/yezi-gpui/src/modals/modal_host.rs` + `theme/` | `3ce119d` | done |
| 169 | `src/test-utils/cardGrid.ts` | 不迁移 | Vitest 测试工具 | `3ce119d` | retired |
| 170 | `src/test-utils/rustSource.ts` | 不迁移 | Vitest 读 Rust 源码工具，Rust 内直接测试替代 | `3ce119d` | retired |
| 171 | `src/test-utils/sourceFiles.ts` | Group 2 Issue 03 / 04 | Rust 守卫测试（`components/mod.rs`, `theme/tests.rs`, `i18n.rs`） | `3ce119d` | done |
| 172 | `src/utils/appHelper.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/utils/app_helper.rs` | `75eb5895` | done |
| 173 | `src/utils/browserLockdown.ts` | 不迁移 | WebView 右键/快捷键禁用，原生 GPUI 无 WebView | `3ce119d` | retired |
| 174 | `src/utils/collectionShare.ts` | Group 5 Issue 05 | `crates/yezi-gpui/src/utils/collection_share.rs` + `crates/yezi-core/src/deeplink.rs` | `3ce119d` | done |
| 175 | `src/utils/density.ts` | Group 2 Issue 02 | `crates/yezi-gpui/src/theme/scale.rs` | `3ce119d` | done |
| 176 | `src/utils/launchpadSubmit.ts` | Group 5 Issue 05 | `crates/yezi-gpui/src/utils/launchpad_submit.rs` | `3ce119d` | done |
| 177 | `src/utils/sanitize.ts` | Group 5 Issue 02 | `crates/yezi-gpui/src/components/markdown_view.rs` | `3ce119d` | done |
| 178 | `src/utils/shareBadge.ts` | Group 5 Issue 05 | `crates/yezi-gpui/src/utils/share_badge.rs` | `3ce119d` | done |
| 179 | `src/views/CategoriesView.tsx` | Group 3 Issue 03 | `crates/yezi-gpui/src/views/categories.rs` | `3ce119d` | done |
| 180 | `src/views/FavoritesView.tsx` | Group 4 Issue 02 | `crates/yezi-gpui/src/views/favorites/mod.rs` | `3ce119d` | done |
| 181 | `src/views/FavoritesView/StarredFeed.tsx` | Group 4 Issue 02 | `crates/yezi-gpui/src/views/favorites/starred_feed.rs` | `3ce119d` | done |
| 182 | `src/views/FavoritesView/WatchReleasesPanel.tsx` | Group 4 Issue 02 | `crates/yezi-gpui/src/views/favorites/watch_releases_panel.rs` | `3ce119d` | done |
| 183 | `src/views/FavoritesView/useStarredFeed.ts` | Group 4 Issue 02 | `crates/yezi-gpui/src/views/favorites/starred_feed.rs` + `stores/starred_store.rs` | `3ce119d` | done |
| 184 | `src/views/FeaturedView.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/mod.rs` | `75eb5895` | done |
| 185 | `src/views/FeaturedView/HeroBanner.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/hero_banner.rs`（已移除同分类 `heroPeers` 条） | `75eb5895` | done |
| 186 | `src/views/FeaturedView/InterestPicker.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/interest_picker.rs`（复用 `components/interest_chips.rs`） | `75eb5895` | done |
| 187 | `src/views/FeaturedView/RecentStrip.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/recent_strip.rs` | `3ce119d` | done |
| 188 | `src/views/FeaturedView/ShelfCard.tsx` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/shelf_card.rs` | `3ce119d` | done |
| 189 | `src/views/FeaturedView/reasons.ts` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/reasons.rs` | `3ce119d` | done |
| 190 | `src/views/FeaturedView/useFeaturedPage.ts` | Group 3 Issue 01 | `crates/yezi-gpui/src/views/featured/mod.rs` | `3ce119d` | done |
| 191 | `src/views/InstalledView.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/mod.rs` | `3ce119d` | done |
| 192 | `src/views/InstalledView/ChangelogDrawer.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/changelog_drawer.rs` | `3ce119d` | done |
| 193 | `src/views/InstalledView/CheckProgressBanner.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/check_progress_banner.rs` | `3ce119d` | done |
| 194 | `src/views/InstalledView/DownloadTaskRow.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/download_task_row.rs` | `3ce119d` | done |
| 195 | `src/views/InstalledView/InlineVersionEditor.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/inline_version_editor.rs` | `3ce119d` | done |
| 196 | `src/views/InstalledView/InstalledItemActions.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/installed_row.rs` | `3ce119d` | done |
| 197 | `src/views/InstalledView/PathText.tsx` | Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/installed_row.rs` + `manage_model.rs` | `3ce119d` | done |
| 198 | `src/views/LatestView.tsx` | Group 3 Issue 03 | `crates/yezi-gpui/src/views/latest.rs` | `3ce119d` | done |
| 199 | `src/views/LaunchpadView.tsx` | Group 3 Issue 05 | `crates/yezi-gpui/src/views/launchpad/mod.rs` | `3ce119d` | done |
| 200 | `src/views/LaunchpadView/DiscussionComposer.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_discussion.rs` | `3ce119d` | done |
| 201 | `src/views/LaunchpadView/DiscussionMarkdown.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_discussion.rs` + `components/markdown_view.rs` | `3ce119d` | done |
| 202 | `src/views/LaunchpadView/LaunchpadCard.tsx` | Group 3 Issue 05 | `crates/yezi-gpui/src/views/launchpad/launchpad_card.rs` | `3ce119d` | done |
| 203 | `src/views/LaunchpadView/LaunchpadDiscussionModal.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_discussion.rs` | `3ce119d` | done |
| 204 | `src/views/LaunchpadView/LaunchpadSubmitModal.tsx` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_submit.rs` | `3ce119d` | done |
| 205 | `src/views/LaunchpadView/discussionFormat.ts` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_discussion.rs` | `3ce119d` | done |
| 206 | `src/views/LaunchpadView/sortLaunchpad.ts` | Group 3 Issue 05 | `crates/yezi-gpui/src/views/launchpad/sort.rs` | `3ce119d` | done |
| 207 | `src/views/LaunchpadView/useLaunchpadDiscussion.ts` | Group 5 Issue 05 | `crates/yezi-gpui/src/modals/launchpad_discussion.rs` | `3ce119d` | done |
| 208 | `src/views/LaunchpadView/useLaunchpadFeed.ts` | Group 3 Issue 05 | `crates/yezi-gpui/src/views/launchpad/feed_state.rs` | `3ce119d` | done |
| 209 | `src/views/PendingView.tsx` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/mod.rs` | `3ce119d` | done |
| 210 | `src/views/SearchResultsView.tsx` | Group 3 Issue 02 | `crates/yezi-gpui/src/views/search/mod.rs` | `3ce119d` | done |
| 211 | `src/views/SearchResultsView/useOnlinePullToLoadMore.ts` | Group 3 Issue 02 | `crates/yezi-gpui/src/views/search/search_controller.rs` + `views/view_shell.rs` | `3ce119d` | done |
| 212 | `src/views/SettingsView.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/mod.rs` | `75eb5895` | done |
| 213 | `src/views/SettingsView/sections/AppearanceSection.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/appearance.rs` | `3ce119d` | done |
| 214 | `src/views/SettingsView/sections/DataManagementSection.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/data_backup.rs` | `3ce119d` | done |
| 215 | `src/views/SettingsView/sections/NetworkDataSection.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/network_account.rs` | `3ce119d` | done |
| 216 | `src/views/SettingsView/sections/StorageSection.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/storage.rs` | `3ce119d` | done |
| 217 | `src/views/SettingsView/sections/UpdatesRulesSection.tsx` | Group 4 Issue 04 | `crates/yezi-gpui/src/views/settings/updates_rules.rs` | `3ce119d` | done |
| 218 | `src/views/TrendsView.tsx` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/mod.rs` | `3ce119d` | done |
| 219 | `src/views/TrendsView/useTrendBoard.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 220 | `src/views/TrendsView/useTrendEnrichment.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 221 | `src/views/TrendsView/useTrendSession.ts` | Group 3 Issue 04 | `crates/yezi-gpui/src/views/trends/trend_session.rs` | `3ce119d` | done |
| 222 | `src/views/ViewShell.tsx` | Group 2 Issue 06 | `crates/yezi-gpui/src/views/view_shell.rs` | `3ce119d` | done |
| 223 | `src/views/manage/ManageFilterBar.tsx` | Group 4 Issue 01 / 02 | `crates/yezi-gpui/src/views/{installed,favorites}/mod.rs`（管理页各自内置筛选栏与 `SegmentedControl`） | `3ce119d` | done |
| 224 | `src/views/manage/ManageHeader.tsx` | Group 4 Issue 01 / 02 | `crates/yezi-gpui/src/views/{installed,favorites}/mod.rs` | `3ce119d` | done |
| 225 | `src/views/manage/ManageMenuItem.tsx` | Group 2 Issue 04 | `crates/yezi-gpui/src/components/flyout_menu.rs` | `3ce119d` | done |
| 226 | `src/views/manage/manageModel.ts` | Group 2 Issue 06 / Group 4 Issue 01 | `crates/yezi-gpui/src/views/installed/manage_model.rs` | `3ce119d` | done |
| 227 | `src/views/manage/rowClick.ts` | Group 4 Issue 01 / Group 2 Issue 06 | `crates/yezi-gpui/src/views/installed/installed_row.rs` + `components/app_card.rs` | `3ce119d` | done |
| 228 | `src/views/pending/PendingDraftForm.tsx` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/draft_form.rs` | `75eb5895` | done |
| 229 | `src/views/pending/PendingListColumn.tsx` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/list_column.rs` | `3ce119d` | done |
| 230 | `src/views/pending/PendingPreviewLane.tsx` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/preview_lane.rs` | `3ce119d` | done |
| 231 | `src/views/pending/PendingRichCard.tsx` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/mod.rs` | `3ce119d` | done |
| 232 | `src/views/pending/draftModel.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/draft_model.rs` | `75eb5895` | done |
| 233 | `src/views/pending/pendingTestHarness.tsx` | 不迁移 | Vitest 测试夹具 | `3ce119d` | retired |
| 234 | `src/views/pending/submitPrefillFlow.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/submit_flow.rs` | `3ce119d` | done |
| 235 | `src/views/pending/usePendingDraftEditor.ts` | Group 4 Issue 03 | `crates/yezi-gpui/src/views/pending/draft_form.rs` | `3ce119d` | done |
| 236 | `src/views/shared/useRowAnnotations.ts` | Group 2 Issue 05 | `crates/yezi-gpui/src/stores/selectors.rs`（行注解选择器） | `3ce119d` | done |
| 237 | `src/views/test-utils/filterFixture.ts` | 不迁移 | Vitest 测试夹具 | `3ce119d` | retired |
| 238 | `src/views/test-utils/trendFixture.ts` | 不迁移 | Vitest 测试夹具 | `3ce119d` | retired |

---

## 5. 前端测试账本（158 个 `3ce119d` 测试文件）

| # | `3ce119d` 测试路径 | 目标 Issue / Rust 测试名 或 失效原因 | 状态 |
|---|---|---|---|
| 1 | `src/App.deepLinkInstallGuard.test.tsx` | Group 5 Issue 01 + Issue 06（`modals::tests::install_confirm_dialog_handles_deeplink_and_unverified_gates_with_context` + `deeplink_router::tests::deeplink_router_covers_all_seven_routes_and_queues_during_blocking_gate`） | done |
| 2 | `src/App.ignoreUpdate.test.tsx` | Group 4 Issue 01 + Group 5 Issue 04（`views::installed::tests` + `modals::rules_manager::tests::rules_manager_mutations_emit_zero_global_toasts_and_unhide_refreshes_catalog`） | done |
| 3 | `src/App.platformFilter.test.tsx` | Group 2 Issue 05（`stores::tests::platform_filter_empty_set_and_json_persistence_parity` & `platform_filter_persists_to_ui_prefs_and_restores_across_restart`） | done |
| 4 | `src/App.platformGuard.test.tsx` | Group 2 Issue 05（`stores::tests::platform_filter_empty_set_and_json_persistence_parity`） | done |
| 5 | `src/App.searchPlatformCounts.test.tsx` | Group 3 Issue 02（`views::search::tests::search_view_keeps_sidebar_counts_dedupes_local_union_online_and_renders_filter_empty`） | done |
| 6 | `src/App.settings.test.tsx` | Group 4 Issue 04（`views::settings::tests::settings_view_consumes_anchor_focus_and_highlights_target` & `network_account::tests::mirror_latency_grades_below_400_at_400_and_failure`） | done |
| 7 | `src/App.starredMoveIn.test.tsx` | Group 4 Issue 02 + Issue 03（`stores::tests::local_library_write_and_set_app_hidden_refresh_catalog_and_restamp_recents` + `views::pending::tests::pending_tab_counts_match_buckets_and_sidebar_pending_count`） | done |
| 8 | `src/App.toasts.test.tsx` | Group 2 Issue 04（`components::feedback::tests::toast_store_enforces_timeouts_dedupe_and_manual_dismiss`） | done |
| 9 | `src/App.toggleFavoriteFailure.test.tsx` | Group 2 Issue 05（`stores::tests::app_store_home_search_counts_and_toggle_favorite_failure_keeps_state`） | done |
| 10 | `src/App.watchNotifications.test.tsx` | Group 2 Issue 05 + Group 4 Issue 02（`stores::tests::app_store_handles_all_10_core_events_and_8_app_events` + `views::favorites::watch_releases_panel::tests::watch_releases_panel_filters_by_platform_and_search_with_matching_count`） | done |
| 11 | `src/app/favoritesUncataloged.test.ts` | Group 4 Issue 02（`views::favorites::uncataloged_join::tests::hidden_cataloged_favorite_hydrates_rich_metadata_without_degrading_to_shell`） | done |
| 12 | `src/app/hooks/useAppSubscriptions.test.tsx` | Group 2 Issue 05（`stores::tests::app_store_handles_all_10_core_events_and_8_app_events` & `lagged_core_event_pump_preserves_terminal_downloads_in_app_store`） | done |
| 13 | `src/app/hooks/useCustomApps.test.tsx` | Group 4 Issue 03（`views::pending::tests::pending_tab_counts_match_buckets_and_sidebar_pending_count`） | done |
| 14 | `src/app/hooks/useDeepLink.test.tsx` | Group 5 Issue 06（`deeplink_router::tests::deeplink_router_covers_all_seven_routes_and_queues_during_blocking_gate` + `single_instance::tests`） | done |
| 15 | `src/app/hooks/useDetailCacheSync.test.tsx` | Group 2 Issue 05 + `gpui-sync-03`（`stores::tests::app_store_handles_all_10_core_events_and_8_app_events` + `stores::repo_enrich_cache::tests` + 刷新世代与缓存一致回归，对标 `75eb5895`） | done |
| 16 | `src/app/hooks/useInstallState.test.tsx` | Group 2 Issue 05 + `gpui-sync-01`（`stores::tests::download_store_terminal_states_and_active_protection` + `stores::app_store::install` `InstallMode` 回归，对标 `75eb5895`） | done |
| 17 | `src/app/hooks/useMyAppsState.test.tsx` | Group 4 Issue 01（`views::installed::manage_model::tests`） | done |
| 18 | `src/app/hooks/usePlatformBackfill.test.tsx` | Group 2 Issue 05（`stores::tests::lazy_backfill_platforms_confirms_cached_empty_as_other`） | done |
| 19 | `src/app/hooks/useReportPlatformCounts.test.tsx` | Group 2 Issue 05（`stores::tests::navigation_and_view_platform_counts_slot_reset_on_switch`） | done |
| 20 | `src/app/hooks/useSearchState.test.tsx` | Group 3 Issue 02（`stores::search_store::tests::search_generation_rejects_out_of_order_responses` & `search_list_envelope_roundtrip_and_query_normalization`） | done |
| 21 | `src/app/hooks/useUpdatesState.test.tsx` | Group 2 Issue 05 + `gpui-sync-01`（`stores::tests::app_store_handles_all_10_core_events_and_8_app_events` + `sidebar_updates_count_excludes_frozen_hidden_and_respects_platform_fallback_chain` + `InstallMode::Update` 回归，对标 `75eb5895`） | done |
| 22 | `src/app/hooks/useViewScrollMemory.test.tsx` | Group 2 Issue 06（`views::view_shell::tests::view_scroll_memory_saves_and_restores_per_view_and_resets_home_search` & `view_shell_restores_scroll_offset_across_view_switches_in_headless_window`） | done |
| 23 | `src/app/hooks/useWatchState.test.tsx` | Group 2 Issue 05 + Group 4 Issue 02（`views::favorites::watch_releases_panel::tests::watch_releases_panel_filters_by_platform_and_search_with_matching_count` + `stores::tests::app_store_handles_all_10_core_events_and_8_app_events`） | done |
| 24 | `src/app/navigation.test.ts` | Group 2 Issue 06（`shell::sidebar::tests::sidebar_covers_all_9_view_types_without_duplicates` & `stores::tests::navigation_and_view_platform_counts_slot_reset_on_switch`） | done |
| 25 | `src/app/selectors.localBadge.test.tsx` | Group 2 Issue 05（`stores::tests::catalog_merge_preserves_blue_priority_local_marks_and_forge_isolation`） | done |
| 26 | `src/app/selectors.platformCounts.test.tsx` | Group 2 Issue 05（`stores::tests::search_query_never_trims_full_catalog_favorites_or_installed_counts`, `sidebar_pending_count_equals_draft_plus_to_submit_plus_submitted`, `app_store_home_search_counts_and_toggle_favorite_failure_keeps_state`） | done |
| 27 | `src/components/AffinityPrivacyRow.test.tsx` | Group 3 Issue 01 + Group 4 Issue 04 + `gpui-sync-04`（`views::featured::tests` + `views::settings::affinity_privacy` + `affinity_interests_row` + `components::interest_chips`，对标 `75eb5895`） | done |
| 28 | `src/components/AppCard.a11y.test.tsx` | Group 2 Issue 06（`components::app_card::tests::app_card_clicks_dispatch_app_detail_and_developer_profile_modals` & `app_row_list_virtualizes_400_rows_and_only_renders_visible_subset`） | done |
| 29 | `src/components/AppCard.movein.test.tsx` | Group 2 Issue 06 + Group 4 Issue 03（`components::app_card::tests::app_card_clicks_dispatch_app_detail_and_developer_profile_modals` + `resolve_move_in_state`） | done |
| 30 | `src/components/AppDetailModal.readme.test.tsx` | Group 5 Issue 02 + `gpui-sync-03`（`components::markdown_view::tests` + `modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads` + README 缓存世代一致性测试，对标 `75eb5895`） | done |
| 31 | `src/components/AppDetailModal.starVerify.test.tsx` | Group 5 Issue 02（`modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 32 | `src/components/AppDetailModal/AppDetailModal.i18n.test.tsx` | Group 5 Issue 02（`i18n::tests` + `modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 33 | `src/components/AppDetailModal/AppDetailModal.switch.test.tsx` | Group 5 Issue 02（`modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 34 | `src/components/AppDetailModal/Header.homepage.test.tsx` | Group 5 Issue 02（`utils::app_helper::tests::homepage_url_validation_rejects_same_repo_and_unsafe_schemes`） | done |
| 35 | `src/components/AppDetailModal/Header.l5cycle.test.tsx` | Group 5 Issue 02（`stores::icon_store::tests::icon_store_enforces_l1_to_l5_monotonicity_and_force_rotation`） | done |
| 36 | `src/components/AppDetailModal/Header.moveIn.test.tsx` | Group 5 Issue 02（`modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 37 | `src/components/AppDetailModal/Header.stars.test.tsx` | Group 5 Issue 02（`modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 38 | `src/components/AppDetailModal/SimilarAppsSection.test.tsx` | Group 5 Issue 02（`modals::tests::app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads`） | done |
| 39 | `src/components/AppIcon.simplify.test.tsx` | Group 2 Issue 04（`components::app_icon::tests`） | done |
| 40 | `src/components/AppIcon.tauri.test.tsx` | 失效原因：WebView/JSON-IPC（测 `convertFileSrc` 与 base64 URI）；原生文件路径加载测试由 `components::app_icon::tests::app_icon_and_cached_avatar_render_local_paths_and_fallback_cleanly` 与 `static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 替代 | retired |
| 41 | `src/components/AppIcon.tone.test.tsx` | 失效原因：WebView CSS 图标明暗反色逻辑在 GPUI 原生路径图标管道中已取消（由 `components::app_icon::tests` 与 `stores::icon_store::tests` 替代） | retired |
| 42 | `src/components/AppImportModal.test.tsx` | Group 5 Issue 04（`modals::app_import::tests::app_import_defaults_to_high_confidence_and_switches_alternative_sources`） | done |
| 43 | `src/components/badgeConsistency.test.tsx` | Group 2 Issue 04（`components::status_tag::tests::resolve_verified_badge_variant_prioritizes_official_over_local` + `components::tests::static_guard_count_display_forbids_custom_count_badges_and_parenthesized_counts`） | done |
| 44 | `src/components/CachedAvatar.test.tsx` | Group 2 Issue 04（`components::app_icon::tests::app_icon_and_cached_avatar_render_local_paths_and_fallback_cleanly`） | done |
| 45 | `src/components/ClientUpdateRow.test.tsx` | Group 4 Issue 04（`views::settings::client_update_row::tests::client_update_emits_toast_when_user_left_settings_page`） | done |
| 46 | `src/components/CollectionPreviewModal.test.tsx` | Group 5 Issue 05（`modals::collection_preview::tests::collection_preview_never_auto_installs_and_only_queues_explicit_selection`） | done |
| 47 | `src/components/CollectionShareModal.test.tsx` | Group 5 Issue 05（`yezi_core::deeplink::tests::build_collection_deeplink_enforces_limits_and_roundtrips` + `utils::collection_share::tests::collection_markdown_escapes_pipes_and_embeds_valid_deeplink`） | done |
| 48 | `src/components/components.i18n.scan.test.ts` | Group 2 Issue 03（`i18n::tests::source_i18n_keys_exist_in_both_locales`） | done |
| 49 | `src/components/countDisplay.test.ts` | Group 2 Issue 04（`components::tests::static_guard_count_display_forbids_custom_count_badges_and_parenthesized_counts` + `i18n::tests::locales_have_no_parenthesized_count_placeholders`） | done |
| 50 | `src/components/cssTokens.test.ts` | Group 2 Issue 02（`theme::tests::static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table`） | done |
| 51 | `src/components/DataBackupRow.backup.test.ts` | Group 4 Issue 04（`views::settings::data_backup::tests::exported_backup_excludes_github_oauth_token_and_ui_prefs`） | done |
| 52 | `src/components/DeveloperProfileModal/DeveloperProfileModal.test.tsx` | Group 5 Issue 03（`modals::developer_profile::tests::developer_profile_modal_offline_state_filter_and_open_detail`） | done |
| 53 | `src/components/DeveloperProfileModal/developerProfileModel.test.ts` | Group 5 Issue 03（`modals::developer_profile::model::tests`） | done |
| 54 | `src/components/ErrorBoundary.test.tsx` | Group 2 Issue 04（`components::tests::shared_primitives_render_in_headless_window` + `components::feedback::tests::feedback_primitives_render_in_headless_window`） | done |
| 55 | `src/components/InstallActionButton.test.tsx` | Group 2 Issue 06（`components::app_card::tests::install_action_resolution_matches_five_states`） | done |
| 56 | `src/components/ModalShell.test.tsx` | Group 5 Issue 01（`modals::tests::{modal_stack_pushes_layers_and_distinguishes_blocking_gates,modal_host_pops_layered_modals_on_escape_and_blocks_ctrl_k}`） | done |
| 57 | `src/components/moveInState.test.ts` | Group 4 Issue 03（`components::app_card::resolve_move_in_state` + `stores::tests::local_library_write_and_set_app_hidden_refresh_catalog_and_restamp_recents`） | done |
| 58 | `src/components/notifications.test.tsx` | Group 2 Issue 04（`components::feedback::tests` + `theme::tests::static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table`） | done |
| 59 | `src/components/OAuthAccountCard.poll-leak.test.tsx` | Group 4 Issue 04（`views::settings::oauth_account_card::tests::oauth_cancel_and_drop_advance_generation_and_prevent_poll_leaks`） | done |
| 60 | `src/components/OAuthAccountCard.test.tsx` | Group 4 Issue 04（`views::settings::oauth_account_card::tests::scope_alert_reports_missing_user_and_org_scopes`） | done |
| 61 | `src/components/RulesManagerModal.test.tsx` | Group 5 Issue 04（`modals::rules_manager::tests::{rules_five_tab_filtering_and_counts_close,rules_manager_mutations_emit_zero_global_toasts_and_unhide_refreshes_catalog}`） | done |
| 62 | `src/components/SettingsComponents.i18n.test.tsx` | Group 4 Issue 04（`i18n::tests::locales_parse_and_have_exact_key_parity` + `source_i18n_keys_exist_in_both_locales`） | done |
| 63 | `src/components/ShareBadgeModal.test.tsx` | Group 5 Issue 05 + `gpui-sync-03`（`modals::share_badge::tests::share_badge_modal_copies_without_writing_global_toast` + 动态徽章 Rust 代理预览，对标 `75eb5895`） | done |
| 64 | `src/components/Sidebar.test.tsx` | Group 2 Issue 06（`shell::sidebar::tests::sidebar_badges_follow_hide_zero_and_platform_chips_filter_and_reset`） | done |
| 65 | `src/components/TitleBar.test.tsx` | Group 2 Issue 06（`shell::titlebar::tests::titlebar_shortcut_ime_guard_and_submit_route_to_home_search` & `titlebar_debounce_history_and_theme_lang_toggles_work`） | done |
| 66 | `src/components/useModalA11y.test.tsx` | Group 5 Issue 01（`modals::tests::modal_host_pops_layered_modals_on_escape_and_blocks_ctrl_k`） | done |
| 67 | `src/config/projectConfig.test.ts` | Group 1 Issue 01（`crates/yezi-core/src/config/tests.rs` 单源 SSOT 已覆盖） | done |
| 68 | `src/demo/handlers/catalog.test.ts` | 失效原因：Demo mock（Live Demo 目录 mock 已随 `src/demo/` 删除） | retired |
| 69 | `src/demo/handlers/demoStore.test.ts` | 失效原因：Demo mock（Live Demo 状态仓库已删除） | retired |
| 70 | `src/demo/handlers/featured.test.ts` | 失效原因：Demo mock（Live Demo 精选 handler 已删除） | retired |
| 71 | `src/demo/handlers/statefulHandlers.test.ts` | 失效原因：Demo mock（Live Demo 有状态 handler 已删除） | retired |
| 72 | `src/demo/mockImportGraph.test.ts` | 失效原因：Demo mock（Vite demo import 图校验已删除） | retired |
| 73 | `src/demo/seed.test.ts` | 失效原因：Demo mock（Live Demo 种子数据测试已删除） | retired |
| 74 | `src/i18n.test.ts` | Group 2 Issue 03（`crates/yezi-gpui/src/i18n.rs::tests`） | done |
| 75 | `src/lib/platformFilter.lifecycle.test.ts` | Group 2 Issue 05（`stores::tests::platform_load_state_three_states_and_loading_filter_rules` & `lazy_backfill_platforms_confirms_cached_empty_as_other`） | done |
| 76 | `src/lib/platformFilter.test.ts` | Group 2 Issue 05（`stores::tests::platform_filter_empty_set_and_json_persistence_parity`） | done |
| 77 | `src/lib/serializedKeyWriter.test.ts` | 失效原因：WebView `localStorage` 串行队列已取消，改由 `yezi-core` SQLite `ui_prefs`（`services::facades::facade_tests::ui_prefs_roundtrip_and_excluded_from_backup_export`）替代 | retired |
| 78 | `src/lib/z-log.test.ts` | 失效原因：WebView/JSON-IPC（WebView console 转发 `z-log.ts` 已取消）；Rust 独立日志测试在 `yezi_core::z_log_tests` | retired |
| 79 | `src/services/api/catalog.allowlist.test.ts` | 失效原因：JSON-IPC（前端 IPC 参数白名单测试）；Rust `services::facades::CatalogFacade` 强类型签名替代 | retired |
| 80 | `src/services/api/cmdAlignment.test.ts` | 失效原因：JSON-IPC（`invoke` 命令名与 `lib.rs` 对齐扫描）；进程内强类型调用消除该风险 | retired |
| 81 | `src/services/api/ipcArgsNaming.test.ts` | 失效原因：JSON-IPC（`camelCase` IPC 入参命名检查）；纯 Rust 进程内调用已无 JSON IPC | retired |
| 82 | `src/services/api/noFrontendFetch.test.ts` | 失效原因：WebView（禁止 React 调 `fetch`）；由 `components::tests::static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 替代 | retired |
| 83 | `src/services/api/revertCollectedApp.test.ts` | Group 4 Issue 03（`yezi_core::db::custom_apps_tests::revert_collected_to_draft_roundtrip` & `revert_collected_rejects_non_collected`） | done |
| 84 | `src/services/api/settings.openUrl.test.ts` | Group 1 Issue 03（`yezi_core::services::system::open_external_url` URL 校验测试） | done |
| 85 | `src/services/assetCache.test.ts` | Group 2 Issue 04 + `gpui-sync-03`（`stores::icon_store::tests::asset_image_cache_enforces_lru_and_rejects_non_local_paths` + 动态徽章 5 分钟 TTL 过期校验，对标 `75eb5895`） | done |
| 86 | `src/services/custom.test.ts` | Group 4 Issue 03（`yezi_core::db::custom_apps_tests` + `views::pending::draft_model::tests::gpui_draft_validation_matches_core_fixture_parity_cases`） | done |
| 87 | `src/services/feed.test.ts` | Group 2 Issue 05（`stores::tests::catalog_merge_preserves_blue_priority_local_marks_and_forge_isolation`） | done |
| 88 | `src/services/iconStore.bounds.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::icon_store_retries_decode_failure_once_and_bounds_entries`） | done |
| 89 | `src/services/iconStore.cycle.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::icon_store_enforces_l1_to_l5_monotonicity_and_force_rotation`） | done |
| 90 | `src/services/iconStore.deepen.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::icon_store_admit_core_icon_ready_and_dedupes_assembled_rows`） | done |
| 91 | `src/services/iconStore.l5badge.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::icon_store_enforces_l1_to_l5_monotonicity_and_force_rotation`） | done |
| 92 | `src/services/iconStore.patch-red.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::icon_store_admit_core_icon_ready_and_dedupes_assembled_rows`） | done |
| 93 | `src/services/iconStore.url-keys.test.ts` | Group 2 Issue 04（`stores::icon_store::tests::is_local_image_path_rejects_remote_http_and_data_uris`） | done |
| 94 | `src/services/iconTone.test.ts` | 失效原因：WebView CSS 图标明暗反色逻辑在 GPUI 原生路径图标管道中已取消 | retired |
| 95 | `src/services/normalizeId.test.ts` | Group 2 Issue 05（`yezi_core::forge::tests` + `stores::tests::catalog_merge_preserves_blue_priority_local_marks_and_forge_isolation`） | done |
| 96 | `src/services/recentViewsMask.test.ts` | Group 2 Issue 05（`stores::tests::recent_views_mask_and_app_settings_parsing`） | done |
| 97 | `src/services/repoEnrichCache.test.ts` | Group 2 Issue 05（`stores::repo_enrich_cache::tests::repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout`） | done |
| 98 | `src/services/search/searchListCache.patch.test.ts` | Group 3 Issue 02（`stores::search_store::tests::logout_clears_private_search_list_cache_and_keeps_public`） | done |
| 99 | `src/services/starred/starredCache.test.ts` | Group 4 Issue 02（`stores::starred_store::tests` + `views::favorites::starred_feed::tests::private_me_starred_cache_clears_immediately_on_logout_and_oauth_expired`） | done |
| 100 | `src/services/starred/starredMemory.test.ts` | Group 4 Issue 02（`stores::starred_store::tests`） | done |
| 101 | `src/services/trends/board.heal.test.ts` | Group 3 Issue 04（`views::trends::tests::trends_view_renders_stale_and_error_banners_and_resets_filter`） | done |
| 102 | `src/services/trends/cache.test.ts` | Group 3 Issue 04（`views::trends::trend_session::tests::trend_opts_roundtrips_and_handles_corrupt_json`） | done |
| 103 | `src/services/trends/enrich-fields.test.ts` | Group 3 Issue 04（`stores::repo_enrich_cache::tests::repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout`） | done |
| 104 | `src/services/trends/enrich.simplify.test.ts` | Group 3 Issue 04（`stores::repo_enrich_cache::tests::repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout`） | done |
| 105 | `src/services/trends/phase1b.test.ts` | Group 3 Issue 04（`views::trends::trend_session::tests::trend_session_discards_stale_board_gen_responses`） | done |
| 106 | `src/services/trends/phase2.test.ts` | Group 3 Issue 04（`views::trends::trend_session::tests::trend_session_discards_stale_board_gen_responses`） | done |
| 107 | `src/services/trends/richcard.test.ts` | Group 3 Issue 04（`stores::repo_enrich_cache::tests::repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout`） | done |
| 108 | `src/services/trends/swr-view.test.tsx` | Group 3 Issue 04（`views::trends::tests::trends_view_renders_stale_and_error_banners_and_resets_filter`） | done |
| 109 | `src/services/trends/swr.test.ts` | Group 3 Issue 04（`views::trends::trend_session::tests::trend_session_discards_stale_board_gen_responses`） | done |
| 110 | `src/services/trends/unit.test.ts` | Group 3 Issue 04（`views::trends::tests::missing_stars_gained_formats_to_none` & `trend_session_preserves_none_stars_gained_without_zero_fill`） | done |
| 111 | `src/styles/buttons.parity.test.tsx` | Group 2 Issue 02 / 04（`theme::tests::radii_weights_fonts_and_ui_scale_match_spec_and_core`） | done |
| 112 | `src/styles/gridBreakpoints.test.ts` | Group 2 Issue 06（`components::app_card::tests::featured_grid_breakpoints_match_baseline_css` & `featured_card_grid_measures_1200_800_799_440_439_widths_in_headless_window`） | done |
| 113 | `src/styles/modalLayers.test.ts` | Group 5 Issue 01（`modals::tests::modal_stack_pushes_layers_and_distinguishes_blocking_gates`） | done |
| 114 | `src/styles/tokens.parity.test.ts` | Group 2 Issue 02（`theme::tests::light_palette_matches_baseline_tokens_css` & `dark_palette_matches_baseline_tokens_css`） | done |
| 115 | `src/useAppSettings.test.tsx` | Group 2 Issue 05（`stores::tests::recent_views_mask_and_app_settings_parsing`） | done |
| 116 | `src/utils/appHelper.assets.test.ts` | Group 2 Issue 05（`utils::app_helper::tests::sorts_assets_by_os_arch_and_recommended_and_filters_non_products`） | done |
| 117 | `src/utils/appHelper.homepage.test.ts` | Group 2 Issue 05（`utils::app_helper::tests::homepage_url_validation_rejects_same_repo_and_unsafe_schemes`） | done |
| 118 | `src/utils/browserLockdown.test.ts` | 失效原因：WebView（浏览器右键/F5/DevTools 屏蔽测试，GPUI 无浏览器壳） | retired |
| 119 | `src/utils/collectionShare.test.ts` | Group 5 Issue 05（`yezi_core::deeplink::tests::build_collection_deeplink_enforces_limits_and_roundtrips` + `utils::collection_share::tests::collection_markdown_escapes_pipes_and_embeds_valid_deeplink`） | done |
| 120 | `src/utils/launchpadSubmit.test.ts` | Group 5 Issue 05（`utils::launchpad_submit::tests::launchpad_submit_validators_and_issue_url_work`） | done |
| 121 | `src/utils/sanitize.test.ts` | Group 5 Issue 02（`components::markdown_view::tests`） | done |
| 122 | `src/utils/shareBadge.test.ts` | Group 5 Issue 05（`utils::share_badge::tests::share_badge_generates_deeplink_markdown_and_escaped_html`） | done |
| 123 | `src/utils/windowSize.parity.test.ts` | Group 1 Issue 04（`yezi_core::window_size::tests::{compute_startup_window_size_uses_defaults_and_ui_scale_when_unsaved,compute_startup_window_size_restores_and_clamps_saved_size}`） | done |
| 124 | `src/views/CategoriesView.test.tsx` | Group 3 Issue 03（`views::categories::tests::categories_view_hall_count_matches_detail_badge_and_restores_sidebar_on_back`） | done |
| 125 | `src/views/FavoritesView.test.tsx` | Group 4 Issue 02（`views::favorites::tests::switching_favorites_tabs_updates_sidebar_platform_counts_and_clears_on_leave`） | done |
| 126 | `src/views/FavoritesView/StarredFeed.test.tsx` | Group 4 Issue 02（`views::favorites::starred_feed::tests::private_me_starred_cache_clears_immediately_on_logout_and_oauth_expired`） | done |
| 127 | `src/views/FeaturedView.test.tsx` | Group 3 Issue 01 + `gpui-sync-04`（`views::featured::tests::featured_view_cold_picker_filter_empty_dismiss_and_affinity_refresh`，对标 `75eb5895`） | done |
| 128 | `src/views/FeaturedView/HeroBanner.test.tsx` | Group 3 Issue 01 + `gpui-sync-04`（`views::featured::tests::six_featured_reasons_format_in_both_locales` + `featured/hero_banner.rs`，已移除同分类 peers 条，对标 `75eb5895`） | done |
| 129 | `src/views/FeaturedView/ShelfCard.test.tsx` | Group 3 Issue 01（`views::featured::tests::six_featured_reasons_format_in_both_locales` & `featured/shelf_card.rs`） | done |
| 130 | `src/views/FeaturedView/shelfSize.parity.test.ts` | Group 3 Issue 01（`views::featured::tests::shelf_size_matches_core_constant`） | done |
| 131 | `src/views/HomeView.search-icon.test.tsx` | Group 3 Issue 02（`views::search::tests::search_view_keeps_sidebar_counts_dedupes_local_union_online_and_renders_filter_empty`） | done |
| 132 | `src/views/InstalledView.loadError.test.tsx` | Group 4 Issue 01（`views::installed::tests::installed_view_platform_empty_focus_updates_and_core_events`） | done |
| 133 | `src/views/InstalledView.test.tsx` | Group 4 Issue 01（`views::installed::manage_model::tests` + `installed_view_platform_empty_focus_updates_and_core_events`） | done |
| 134 | `src/views/LatestView.test.tsx` | Group 3 Issue 03（`views::latest::tests::latest_view_title_badge_matches_backend_total_and_clears_sidebar_on_leave` & `allowed_ids_passes_empty_vec_when_no_platform_selected`） | done |
| 135 | `src/views/LaunchpadView.test.tsx` | Group 3 Issue 05（`views::launchpad::tests::launchpad_view_never_writes_to_catalog_and_redirects_logged_out_star` & `sort_launchpad_items_supports_all_three_deterministic_modes`） | done |
| 136 | `src/views/LaunchpadView/discussionFormat.test.ts` | Group 5 Issue 05（`modals::launchpad_discussion::tests::discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate`） | done |
| 137 | `src/views/LaunchpadView/DiscussionMarkdown.test.tsx` | Group 5 Issue 05（`components::markdown_view::tests` + `modals::launchpad_discussion::tests`） | done |
| 138 | `src/views/LaunchpadView/LaunchpadDiscussionModal.test.tsx` | Group 5 Issue 05（`modals::launchpad_discussion::tests::discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate`） | done |
| 139 | `src/views/LaunchpadView/LaunchpadSubmitModal.test.tsx` | Group 5 Issue 05（`modals::launchpad_submit::tests::launchpad_submit_preflight_controls_submit_eligibility`） | done |
| 140 | `src/views/LaunchpadView/useLaunchpadDiscussion.test.tsx` | Group 5 Issue 05（`modals::launchpad_discussion::tests::discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate`） | done |
| 141 | `src/views/LaunchpadView/useLaunchpadFeed.test.tsx` | Group 3 Issue 05（`views::launchpad::feed_state::tests::mutation_ver_fence_blocks_stale_pulse_overwrite_and_supports_rollback`） | done |
| 142 | `src/views/manage/rowClick.test.tsx` | Group 2 Issue 06（`components::app_card::tests::app_card_clicks_dispatch_app_detail_and_developer_profile_modals`） | done |
| 143 | `src/views/noDirectInvoke.test.ts` | 失效原因：JSON-IPC（禁止视图直接导入 `api/client`）；由 `components::tests::static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 与 Rust 强类型 `CoreRuntime` 门面替代 | retired |
| 144 | `src/views/pending/PendingPreviewLane.test.tsx` | Group 4 Issue 03（`views::pending::draft_model::tests::pending_section_prefs_roundtrip_preserves_b_and_c`） | done |
| 145 | `src/views/PendingView.pr.test.tsx` | Group 4 Issue 03（`views::pending::submit_flow::tests`） | done |
| 146 | `src/views/PendingView.test.tsx` | Group 4 Issue 03（`views::pending::tests::pending_tab_counts_match_buckets_and_sidebar_pending_count`） | done |
| 147 | `src/views/PendingView.validationParity.test.ts` | 迁移至 `crates/yezi-core/src/db/custom_apps_tests.rs::draft_validation_matches_shared_parity_cases` + `views::pending::draft_model::tests::gpui_draft_validation_matches_core_fixture_parity_cases` | done |
| 148 | `src/views/SearchResultsView.alternatives.test.tsx` | Group 3 Issue 02（`views::search::tests::alternative_hint_matches_commercial_keywords_only_when_name_misses`） | done |
| 149 | `src/views/SearchResultsView.localBadgeTiming.test.tsx` | Group 3 Issue 02（`views::search::tests::search_view_keeps_sidebar_counts_dedupes_local_union_online_and_renders_filter_empty`） | done |
| 150 | `src/views/SearchResultsView.online-more.test.tsx` | Group 3 Issue 02（`views::search::tests::online_load_more_appends_next_page_only_when_more_pages_and_idle`） | done |
| 151 | `src/views/SearchResultsView/useOnlinePullToLoadMore.test.tsx` | Group 3 Issue 02（`views::search::tests::near_bottom_pull_loads_one_online_page_per_cooldown_window` + `views::view_shell::tests::near_bottom_gate_fires_only_on_transition_and_rearms_on_growth_or_reset`） | done |
| 152 | `src/views/SettingsView.test.tsx` | Group 4 Issue 04（`views::settings::tests::settings_view_consumes_anchor_focus_and_highlights_target`） | done |
| 153 | `src/views/TrendsView.badges.test.tsx` | Group 3 Issue 04（`views::trends::tests::missing_stars_gained_formats_to_none`） | done |
| 154 | `src/views/TrendsView.localBadge.test.tsx` | Group 3 Issue 04（`views::trends::trend_card::tests::trend_row_local_badge_follows_local_library_hits_with_verified_priority`） | done |
| 155 | `src/views/TrendsView.mountFetch.test.tsx` | Group 3 Issue 04（`views::trends::trend_session::tests::trend_session_discards_stale_board_gen_responses`） | done |
| 156 | `src/views/TrendsView.paintSync.test.tsx` | Group 3 Issue 04（`views::trends::tests::trends_view_renders_stale_and_error_banners_and_resets_filter`） | done |
| 157 | `src/views/TrendsView.test.tsx` | Group 3 Issue 04（`views::trends::tests::trends_view_renders_stale_and_error_banners_and_resets_filter`） | done |
| 158 | `src/views/views.i18n.test.tsx` | Group 2 Issue 03（`i18n::tests::{locales_parse_and_have_exact_key_parity,source_i18n_keys_exist_in_both_locales}`） | done |

---

## 6. 后端 Tauri 命令 → `CoreRuntime` 领域门面映射账本（111 项全覆盖）

> 对标基线 `3ce119d` 并同步对齐至 `main` `75eb5895`（`v0.2.7`）（`src-tauri/src/lib.rs` `invoke_handler`，109 个 `commands::*` + 2 个 `z_log::*` = 111 项），另补充 GPUI 运行时需要的 `InstallerFacade::downloads_snapshot` 与 `SettingsFacade::ui_prefs_*`。

| # | `3ce119d` 命令 | 目标领域门面方法 / 删除原因 | 状态 |
|---|---|---|---|
| 1 | `commands::search_apps` | `rt.catalog().search_apps(query, limit, offset)` | done |
| 2 | `commands::search_apps_online` | `rt.catalog().search_apps_online(query, search_id, page, per_page, force_refresh)` | done |
| 3 | `commands::enrich_trend_repos` | `rt.catalog().enrich_trend_repos(repos, board, force_refresh)` | done |
| 4 | `commands::get_category_apps` | `rt.catalog().get_category_apps(category, page, per_page, allowed_ids)` | done |
| 5 | `commands::get_latest_catalog_apps` | `rt.catalog().get_latest_catalog_apps(window, page, per_page, allowed_ids)` | done |
| 6 | `commands::get_featured_page` | `rt.catalog().get_featured_page(visit_seed, allowed_ids)`（底层经 `services::recommend` 委托 `crate::recommend`） | done |
| 7 | `commands::sync_catalog` | `rt.catalog().sync_catalog(force)` | done |
| 8 | `commands::consume_startup_catalog_synced` | `rt.catalog().consume_startup_catalog_synced()` | done |
| 9 | `commands::get_search_list_cache` | `rt.catalog().get_search_list_cache(cache_key)` | done |
| 10 | `commands::save_search_list_cache` | `rt.catalog().save_search_list_cache(cache_key, norm_query, payload_json, has_private)` | done |
| 11 | `commands::get_app_details` | `rt.detail().get_app_details(id, force_refresh)` | done |
| 12 | `commands::get_similar_apps` | `rt.detail().get_similar_apps(query)`（相似度计算由 `crate::recommend` 提供） | done |
| 13 | `commands::resolve_collection_apps` | `rt.detail().resolve_collection_apps(app_ids)` | done |
| 14 | `commands::get_platforms_lite` | `rt.detail().get_platforms_lite(id, force_refresh)` | done |
| 15 | `commands::get_cached_app_details_batch` | `rt.detail().get_cached_app_details_batch(ids)` | done |
| 16 | `commands::get_confirmed_icons_batch` | `rt.detail().get_confirmed_icons_batch(ids)` | done |
| 17 | `commands::get_repo_cards_batch` | `rt.detail().get_repo_cards_batch(ids)` | done |
| 18 | `commands::get_readme_variants` | `rt.detail().get_readme_variants(app_id, force_refresh)` | done |
| 19 | `commands::fetch_or_cache_asset_url` | `rt.detail().fetch_or_cache_asset(url, app_id)`（返回本地绝对路径 `PathBuf`；动态徽章经 `cache/assets-dynamic/` 5 分钟短时代理，不入 `asset_cache`） | done |
| 20 | `commands::list_custom_apps` | `rt.custom().list_custom_apps(include_archived)` | done |
| 21 | `commands::save_custom_app` | `rt.custom().save_custom_app(item)` | done |
| 22 | `commands::delete_custom_app` | `rt.custom().delete_custom_app(id)` | done |
| 23 | `commands::collect_local_app` | `rt.custom().collect_local_app(id)` | done |
| 24 | `commands::revert_collected_to_draft` | `rt.custom().revert_collected_to_draft(id)` | done |
| 25 | `commands::withdraw_submitted` | `rt.custom().withdraw_submitted(id)` | done |
| 26 | `commands::mark_submitted` | `rt.custom().mark_submitted(id, pr_url)` | done |
| 27 | `commands::get_custom_app_pr_url` | `rt.custom().get_custom_app_pr_url(id)` | done |
| 28 | `commands::get_custom_app_pr_payload` | `rt.custom().get_custom_app_pr_payload(id)` | done |
| 29 | `commands::get_license_allowlist` | `rt.custom().get_license_allowlist()` | done |
| 30 | `commands::get_installed_apps` | `rt.installer().get_installed_apps()` | done |
| 31 | `commands::install_app` | `rt.installer().install_app(req: InstallRequest)`（强类型 `InstallMode`：`Install` / `Update` / `Auto`） | done |
| 32 | `commands::download_asset` | `rt.installer().download_asset(app_id, asset_name)` | done |
| 33 | `commands::cancel_download` | `rt.installer().cancel_download(app_id)` | done |
| 34 | `commands::show_file_in_folder` | `rt.installer().show_file_in_folder(path)` | done |
| 35 | `commands::open_folder` | `rt.installer().open_folder(path)` | done |
| 36 | `commands::uninstall_app` | `rt.installer().uninstall_app(app_id)` | done |
| 37 | `commands::unmanage_app` | `rt.installer().unmanage_app(app_id)` | done |
| 38 | `commands::launch_app` | `rt.installer().launch_app(app_id)` | done |
| 39 | `commands::probe_app_version` | `rt.installer().probe_app_version(app_id)` | done |
| 40 | `commands::set_app_version` | `rt.installer().set_app_version(app_id, version)` | done |
| 41 | `commands::check_for_updates` | `rt.updates().check_for_updates(force_refresh)` | done |
| 42 | `commands::get_cached_updates` | `rt.updates().get_cached_updates()` | done |
| 43 | `commands::get_update_rules` | `rt.updates().get_update_rules()` | done |
| 44 | `commands::set_app_skip_version` | `rt.updates().set_app_skip_version(app_id, version)` | done |
| 45 | `commands::set_app_frozen` | `rt.updates().set_app_frozen(app_id, is_frozen)` | done |
| 46 | `commands::set_app_hidden` | `rt.updates().set_app_hidden(app_id, is_hidden)` | done |
| 47 | `commands::scan_and_match_local_apps` | `rt.scanner().scan_and_match_local_apps()` | done |
| 48 | `commands::import_matched_apps` | `rt.scanner().import_matched_apps(apps)` | done |
| 49 | `commands::list_custom_scan_dirs` | `rt.scanner().list_custom_scan_dirs()` | done |
| 50 | `commands::save_custom_scan_dirs` | `rt.scanner().save_custom_scan_dirs(dirs)` | done |
| 51 | `commands::get_favorites` | `rt.social().get_favorites()` | done |
| 52 | `commands::get_favorite_entries` | `rt.social().get_favorite_entries()` | done |
| 53 | `commands::toggle_favorite` | `rt.social().toggle_favorite(app_id)` | done |
| 54 | `commands::record_search_query` | `rt.social().record_search_query(query)` | done |
| 55 | `commands::get_search_history` | `rt.social().get_search_history()` | done |
| 56 | `commands::clear_search_history` | `rt.social().clear_search_history()` | done |
| 57 | `commands::remove_search_query` | `rt.social().remove_search_query(query)` | done |
| 58 | `commands::record_app_view` | `rt.social().record_app_view(app_id)` | done |
| 59 | `commands::get_recently_viewed_apps` | `rt.social().get_recently_viewed_apps()` | done |
| 60 | `commands::watch_app` | `rt.social().watch_app(app_id)` | done |
| 61 | `commands::unwatch_app` | `rt.social().unwatch_app(app_id)` | done |
| 62 | `commands::get_watched_apps` | `rt.social().get_watched_apps()` | done |
| 63 | `commands::get_watch_notifications` | `rt.social().get_watch_notifications()` | done |
| 64 | `commands::check_watched_updates` | `rt.social().check_watched_updates(force_refresh)` | done |
| 65 | `commands::dismiss_watch_notification` | `rt.social().dismiss_watch_notification(app_id)` | done |
| 66 | `commands::get_dismissed_watch_notifications` | `rt.social().get_dismissed_watch_notifications()` | done |
| 67 | `commands::restore_watch_notification` | `rt.social().restore_watch_notification(app_id)` | done |
| 68 | `commands::get_affinity_profile_summary` | `rt.social().get_affinity_profile_summary()`（`services::recommend` / `crate::recommend`） | done |
| 69 | `commands::save_interest_seeds` | `rt.social().save_interest_seeds(categories)`（`services::recommend` / `crate::recommend`） | done |
| 70 | `commands::dismiss_featured` | `rt.social().dismiss_featured(target, scope, app_id)`（`services::recommend` / `crate::recommend`） | done |
| 71 | `commands::clear_feed_feedback` | `rt.social().clear_feed_feedback()`（`services::recommend` / `crate::recommend`） | done |
| 72 | `commands::sync_affinity_signals` | `rt.social().sync_affinity_signals()`（`services::recommend` / `crate::recommend`） | done |
| 73 | `commands::import_user_data` | `rt.social().import_user_data(json)` | done |
| 74 | `commands::export_backup_file` | `rt.social().export_backup_to(path)`（另保留 `export_raw_backup_to(path, content)` 供纯 JSON 写出） | done |
| 75 | `commands::get_developer_profile` | `rt.forge().get_developer_profile(developer)` | done |
| 76 | `commands::list_github_starred` | `rt.forge().list_github_starred(username, page, per_page, force_refresh)` | done |
| 77 | `commands::get_starred_feed_cache` | `rt.forge().get_starred_feed_cache(cache_key)` | done |
| 78 | `commands::save_starred_feed_cache` | `rt.forge().save_starred_feed_cache(cache_key, owner_scope, payload_json)` | done |
| 79 | `commands::get_launchpad_feed` | `rt.launchpad().get_launchpad_feed(force_refresh)` | done |
| 80 | `commands::sync_launchpad_discussions` | `rt.launchpad().sync_launchpad_discussions(force_refresh)` | done |
| 81 | `commands::get_launchpad_discussion` | `rt.launchpad().get_launchpad_discussion(discussion_repo, discussion_number, cursor, force_refresh)` | done |
| 82 | `commands::add_launchpad_comment` | `rt.launchpad().add_launchpad_comment(discussion_repo, discussion_number, discussion_id, body, reply_to_id)` | done |
| 83 | `commands::toggle_launchpad_upvote` | `rt.launchpad().toggle_launchpad_upvote(discussion_repo, discussion_number, subject_id, currently_upvoted)` | done |
| 84 | `commands::toggle_launchpad_comment_upvote` | `rt.launchpad().toggle_launchpad_comment_upvote(discussion_repo, discussion_number, comment_id, currently_upvoted)` | done |
| 85 | `commands::toggle_launchpad_reaction` | `rt.launchpad().toggle_launchpad_reaction(discussion_repo, discussion_number, subject_id, content, currently_reacted)` | done |
| 86 | `commands::preflight_launchpad_submission` | `rt.launchpad().preflight_launchpad_submission(repo_url, custom_icon_url)` | done |
| 87 | `commands::oauth_device_start` | `rt.oauth().oauth_device_start()` | done |
| 88 | `commands::oauth_device_poll` | `rt.oauth().oauth_device_poll(device_code)` | done |
| 89 | `commands::get_oauth_user` | `rt.oauth().get_oauth_user()` | done |
| 90 | `commands::oauth_logout` | `rt.oauth().oauth_logout()` | done |
| 91 | `commands::star_app` | `rt.oauth().star_app(app_id)` | done |
| 92 | `commands::unstar_app` | `rt.oauth().unstar_app(app_id)` | done |
| 93 | `commands::fetch_starred_status` | `rt.oauth().fetch_starred_status(app_id)` | done |
| 94 | `commands::check_github_following` | `rt.oauth().check_github_following(username, is_org)` | done |
| 95 | `commands::follow_github_user` | `rt.oauth().follow_github_user(username, is_org)` | done |
| 96 | `commands::unfollow_github_user` | `rt.oauth().unfollow_github_user(username, is_org)` | done |
| 97 | `commands::get_or_fetch_icon` | `rt.icons().get_or_fetch_icon(app_id, remote_url)`（返回 `IconHit { path: PathBuf, .. }`） | done |
| 98 | `commands::cycle_app_icon` | `rt.icons().cycle_app_icon(app_id)` | done |
| 99 | `commands::restore_or_fetch_icon_cycle` | `rt.icons().restore_or_fetch_icon_cycle(app_id)` | done |
| 100 | `commands::get_trend_board` | `rt.trends().get_trend_board(board, language, category, force_refresh)` | done |
| 101 | `commands::get_runtime_config` | `rt.settings().get_runtime_config()` | done |
| 102 | `commands::get_settings` | `rt.settings().get_settings()` | done |
| 103 | `commands::save_setting` | `rt.settings().save_setting(key, value)` | done |
| 104 | `commands::switch_mirror` | `rt.network().switch_mirror(mirror_id)` | done |
| 105 | `commands::test_proxy` | `rt.network().test_proxy(proxy_url)` | done |
| 106 | `commands::handle_deep_link` | `rt.system().handle_deep_link(url)` | done |
| 107 | `commands::get_cli_deep_link` | `rt.system().get_cli_deep_link()` | done |
| 108 | `commands::open_url` | `rt.system().open_url(url)` | done |
| 109 | `commands::select_folder` | 已删除：GPUI 原生文件/目录选择（`prompt_for_paths` / `prompt_for_new_path`）取代 | retired |
| 110 | `z_log::zlog_get_dir` | 已删除 IPC 形态：由 `CoreRuntime.paths.log_dir`（Group 1 Issue 02 / 04）取代 | retired |
| 111 | `z_log::zlog_export_bundle` | 已删除 IPC 形态：由 `z_log::export_log_bundle(log_dir, out_path)`（Group 1 Issue 04）取代 | retired |

---

## 7. `main` 跨分支同步比对（`b9820787..75eb5895` / `v0.2.7`）

比对命令：`git log --oneline --reverse b9820787..75eb5895`（`v0.2.7` 标签指向 `75eb5895`，共 13 笔提交，已全部完成同步或明确标注 N/A，零未闭环缺口）。

### 7.1 `main` 提交逐笔同步账本（13 / 13 已闭环）

| `main` 提交 | 改动摘要 | `gpui` 分支同步结论 | 状态 |
|---|---|---|---|
| `df4630d`、`9d098a3`、`6d14c8a` | 统一安装与原位更新引擎、`InstallMode` / `InstallScope`、PE 静态嗅探、zip-slip 守卫与 ADR-0035 | 已随 `gpui-sync-01`（`dc2d168`、`6b44db0`、`f2e1812`）与 SQLite v11 同步闭环；`src/demo/` 为 N/A | done |
| `ccb0e75` | 统一应用数据与日志到配置目录，WebView 目录仅留缓存 | 已随 `44f74c1` 同步闭环（GPUI 无 WebView 缓存目录） | done |
| `7f7ecd9` | README 缓存世代一致性、TTL 旁路、OAuth 清理与刷新竞态修复 | 已随 `gpui-sync-03`（`e831cd9`、`84149df`）同步闭环 | done |
| `0b8de1d` | README macOS 徽标与 `.dmg` 下载说明 | 已随 `40809b9` 同步闭环 | done |
| `fa279c1`、`f1840dc` | 500KB 安装包体积门禁、用户配置模板自动生成、解锁 `catalog.submit_issue_url`、详情 TTL 兜底与 `config.toml` 测试解耦 | 已随 `gpui-sync-02`（`56c3d17`、`fbd3e42`）同步闭环 | done |
| `dae3e38`、`254bc1c`、`7616add` | `recommend/` 推荐引擎抽离、移除 `HeroBanner` 同分类 peers 条、设置页重选/清空兴趣方向（`InterestChips` / `AffinityInterestsRow`） | 已随 `gpui-sync-04`（`2179bfa`、`b16ee1f`）同步闭环 | done |
| `1a17b7e` | 动态徽章 Rust 短时代理与前端 CSP 收紧 | 动态徽章后端短时代理（`DynamicAssetCache` / `cache/assets-dynamic/`）与 `ShareBadgeModal` 预览已随 `gpui-sync-03`（`e831cd9`、`84149df`）同步闭环；Tauri WebView CSP 对原生 GPUI 为 N/A（由 `static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client` 静态守卫保证） | done |
| `75eb589` | `asset_fetch` clippy `filter_map_bool_then` 与全仓 `rustfmt` 清理 | 已随 `gpui-sync-02/03/04` 同步闭环 | done |

### 7.2 基线后 `main` 新增前端文件映射（`3ce119d..75eb5895`）

| `main` 新增路径 | 目标 GPUI 模块 / 处理方式 | 对标 SHA | 状态 |
|---|---|---|---|
| `src/components/InterestChips.tsx` | `crates/yezi-gpui/src/components/interest_chips.rs` | `75eb5895` | done |
| `src/components/AffinityInterestsRow.tsx` | `crates/yezi-gpui/src/views/settings/affinity_interests_row.rs` | `75eb5895` | done |
| `src/demo/**` 同步改动 | Live Demo 与 Tauri mock 在 `gpui` 分支已移除，无需移植 | `75eb5895` | retired |

> 注：`main` 在 `v0.2.7`（`75eb5895`）之后新增了独立样式提交 `14b943a`（`style(ui): remove AI-template look across all pages`），位于本轮 `gpui-sync-01..05`（对标 `v0.2.7` / `75eb5895`）基线之后，留待下一同步周期评估。
