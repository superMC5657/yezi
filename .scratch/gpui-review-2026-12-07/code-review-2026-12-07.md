# GPUI 全量代码审查报告（`gpui` vs `main`，Specs `gpui-01` ~ `gpui-06`）

- **审查日期**: 2026-12-07
- **审查范围**: `main`（`03e3ce4a`）→ `gpui`（`066d2c7e`，merge-base `b9820787`），共 20 个提交、1,067 个变更文件（`+90,054 / -107,377` 行）
- **审查方法**: 双轴独立并行只读审查（9 路独立子代理：Standards 3 路覆盖 Core/Xtask/Infra、GPUI 底座/Shell/Stores/Components、GPUI Views/Modals/Docs；Spec 6 路分别逐条核对 `gpui-01` 至 `gpui-06` 共 6 组 Spec 与 30 个 Issue）
- **对照标准（Standards 轴）**: `AGENTS.md`、`CONTRIBUTING.md`、`CONTEXT.md`（领域词汇表 + D1–D10）、`docs/count-display.md`、`docs/notifications.md`、`docs/logging.md`、`docs/adr/0035-gpui-native-frontend-architecture.md` 及 Fowler（_Refactoring_, ch.3）基线代码异味
- **对照规格（Spec 轴）**: `.scratch/gpui-migration/map.md`、`.scratch/gpui-migration/parity-ledger.md`、`.scratch/gpui-01-core-decoupling/` 至 `.scratch/gpui-06-packaging-cutover-and-verification/` 全部 `spec.md` 与 `issues/*.md`

---

## Standards

### (a) Hard Violations（违反仓库文档规范）

#### 1. 通道隔离、SSOT 与架构不变量（`ADR-0035` / `CONTEXT.md` D2・D4・D5・词汇表）

1. **Preview 通道 Windows 卸载器会误删 Stable 用户数据**（`ADR-0035` §5、`docs/logging.md` §1）
   - **位置**: `xtask/src/bundle.rs:156`、`xtask/src/workspace.rs:6`、`packaging/windows/installer.nsi:572-575`
   - **事实**: `xtask bundle` 无条件传入 `-DBUNDLEID=com.yezi.app`（忽略 `channel`），`installer.nsi` 在卸载勾选「删除应用数据」时执行 `RmDir /r "$APPDATA\${BUNDLEID}"` 与 `RmDir /r "$LOCALAPPDATA\${BUNDLEID}"`。
   - **影响**: 卸载 GPUI `preview` 版本并勾选删除数据时，会直接删除 Tauri `stable` 的 `%APPDATA%\com.yezi.app` 与 `%LOCALAPPDATA%\com.yezi.app`，却遗留 `com.yezi.app.preview`。

2. **外部 `config.toml` 发现路径忽略已编译 `[app]` 通道与标识**（`CONTEXT.md`「统一配置中枢」、`AGENTS.md`、`ADR-0035` §5）
   - **位置**: `crates/yezi-core/src/config/mod.rs:52-69` vs `crates/yezi-core/src/config/schema.rs:46-48, 77-84`
   - **事实**: `get_project_config()` 先解析内嵌 `config.toml` 得到 `compiled`，但调用 `external_config_candidates()` 时硬编码 `&AppConfig::default()`（写死 `channel = "preview"`），未传 `&compiled.app`。切到 `channel = "stable"` 后仍查找 `com.yezi.app.preview/config.toml`。

3. **`xtask` 多处硬编码违背 `config.toml` SSOT**（`AGENTS.md`、`CONTEXT.md`「统一配置中枢」）
   - **位置**: `xtask/src/workspace.rs:6, 10`、`xtask/src/latest_json.rs:158, 198`
   - **事实**: 已读取根 `config.toml` 的 `[app].channel`，但仍硬编码 `BUNDLE_ID = "com.yezi.app"`、`HOMEPAGE = "https://yezi-webx.pages.dev"` 与 `"https://gh-proxy.com/"`，未从 `config.toml` 的 `[app].identifier`、`[site].web_base_url`、`[network].default_mirror_url` 读取。

4. **`ui_prefs` 平台筛选键与 `yezi-core` 权威常量分叉**（SSOT 偏离）
   - **位置**: `crates/yezi-gpui/src/stores/platform_filter.rs:9`、`crates/yezi-gpui/src/stores/app_store.rs:241-270` vs `crates/yezi-core/src/db/settings.rs:133`
   - **事实**: `platform_filter.rs` 定义 `"ui.platform_filter.selected"` 并始终写入该键，而 `yezi-core` 的权威常量为 `UI_PREF_PLATFORM_FILTER = "ui.filter.platforms"`（`app_store.rs` 读时做了回退兼容，写时仍写入非权威键）。

5. **D5 违规：自更新下载每次新建非池化 `reqwest::Client` 且缺少自定义镜像 `no_proxy` 豁免**（`CONTEXT.md` D5）
   - **位置**: `crates/yezi-core/src/self_update/verify.rs:158, 250-265`
   - **事实**: `build_self_update_download_client()` 每次调用新建独立 `reqwest::Client`（未按代理签名池化复用），且向 `apply_proxy_snapshot` 传入 `&[]`，自定义镜像 host 不会被豁免系统代理。

6. **D2 违规：`TitleBar` 绕过 `AppStore` 直接调用 `YeziGlobal` 核心服务**（`CONTEXT.md` D2）
   - **位置**: `crates/yezi-gpui/src/shell/titlebar.rs:237-309, 420-487`
   - **事实**: 直接通过 `YeziGlobal::try_global(cx)` 调用 `core.catalog().search_apps(...)`、`core.social()` 搜索历史读写及 `core.settings().save_setting(...)`，绕开了 `AppStore` 边界。

7. **D4 违规：功能性 Emoji 替代单色矢量 SVG**（`CONTEXT.md` D4 & 词汇表「单色矢量图标体系」）
   - **位置**:
     - `crates/yezi-gpui/locales/zh-CN.json:98` & `en-US.json:98`（`proxy_save_failed`: 含 `❌`）
     - `crates/yezi-gpui/locales/zh-CN.json:116` & `en-US.json:116`（`catalog_warn_custom`: 含 `⚠️`）
     - `crates/yezi-gpui/locales/zh-CN.json:465` & `en-US.json:465`（`uninstalling`: 含 `⏳`，且 `crates/yezi-gpui/src/components/app_card.rs:222-225` 与 `YeziIcon::LoaderCircle` 并排渲染）

8. **D4 违规：直接导入 `gpui_component::IconName` 绕过 `YeziIcon` 单色体系**（`CONTEXT.md` D4）
   - **位置**: `crates/yezi-gpui/src/views/pending/preview_lane.rs:13, 39`
   - **事实**: 使用 `Icon::new(IconName::ChevronLeft)` 而非 `YeziIcon::ChevronLeft`。

9. **D4 / 排版缩放违规：硬编码像素字号绕过 `theme.typography`**
   - **位置**:
     - `crates/yezi-gpui/src/views/trends/mod.rs:588, 596`
     - `crates/yezi-gpui/src/views/trends/trend_card.rs:100, 143, 282, 295, 302, 349, 408`
     - `crates/yezi-gpui/src/views/launchpad/mod.rs:598, 606, 761, 797`
     - `crates/yezi-gpui/src/views/launchpad/launchpad_card.rs:254, 309, 316, 331, 354, 403, 450, 503, 570`
     - `crates/yezi-gpui/src/modals/share_badge.rs:220`（`text_size(px(11.0))`）
   - **影响**: 忽略用户字号与缩放配置。

10. **领域不变量与术语表 / i18n 违规**（`CONTEXT.md` §一）
    - `crates/yezi-gpui/src/modals/app_import.rs:30`：`const MAX_CUSTOM_SCAN_DIRS: usize = 16;`，与 `CONTEXT.md:36` 及 `views/settings/storage.rs:20` 的「至多 20 项」矛盾。
    - `crates/yezi-gpui/locales/zh-CN.json:1111`：`"stat_feedback": "已屏蔽推荐: {{count}}"` 使用术语表明确禁止的「屏蔽」（`CONTEXT.md:70` 推荐负反馈）。
    - `crates/yezi-gpui/locales/en-US.json:233`：`"custom_badge": "Draft"` 与中文 `"自维护"` 混淆 `Maintained`（`CONTEXT.md:53`）与 `Draft`（`CONTEXT.md:51`）。
    - 硬编码未本地化文案或原始内部键：
      - `crates/yezi-gpui/src/modals/launchpad_submit.rs:346`（渲染原始 `cat.as_key()` 如 `"dev"`/`"ops"`）
      - `crates/yezi-gpui/src/modals/install_confirm.rs:334`（`"Asset:"`）
      - `crates/yezi-gpui/src/modals/app_detail/install_actions.rs:281`（`"Portable Install"`）
      - `crates/yezi-gpui/src/modals/app_detail/asset_list.rs:114`（`"Portable"`）
      - `crates/yezi-gpui/src/modals/app_detail/header.rs:598`（`"Forks {}"`）
      - `crates/yezi-gpui/src/modals/developer_profile/profile_header.rs:311`（`"Following"`）
      - `crates/yezi-gpui/src/views/pending/draft_form.rs:552, 952, 963`（`"SPDX OK: ..."`、`"install_dirs"`、`"search_subdirs"`）

#### 2. 数量显示规范违规（`docs/count-display.md`）

11. **星标页「收藏」「关注」Tab 角标显示未筛选总数**（`docs/count-display.md:45, 70`）
    - **位置**: `crates/yezi-gpui/src/views/favorites/mod.rs:389-393`
    - **事实**: 传入 `fav_pool.len()` 与 `watch_pool.len()`，而非受平台筛选和页内搜索过滤后的 `visible_favs.len()` / `visible_watched.len()`。

12. **0/6 平台全不选时的 `FilterEmptyState` 在多个视图失效或参数错位**（`docs/count-display.md:49`）
    - `crates/yezi-gpui/src/views/favorites/mod.rs:404, 417-460, 522-538`：`has_platform_filter = !selected_platforms.is_empty()` 致「关注」签 0/6 时落空渲染空白；「收藏」签 0/6 且池空时误渲染 `EmptyState`。
    - `crates/yezi-gpui/src/views/installed/mod.rs:358, 424-502` & `crates/yezi-gpui/src/views/pending/mod.rs:586-601`：底层为空且 0/6 时误渲染 `EmptyState`；`Downloads` 签未检查 0/6。
    - `crates/yezi-gpui/src/views/trends/mod.rs:667-676` & `crates/yezi-gpui/src/views/launchpad/mod.rs:676-685`：`FilterEmptyState::new(id, title, reset_label, on_reset)` 位置参数错位，传入 `(t(title), t(desc), t(reset_label), cb)`，导致本地化标题被当作 `ElementId`、描述被当成主标题、正文缺失；且仅在 `unfiltered > 0` 时渲染。

13. **收录页平台分布计数作用域错误且漏算 `Android` / `Ios`**（`docs/count-display.md:53`）
    - **位置**: `crates/yezi-gpui/src/views/pending/draft_model.rs:245-252, 307-325`
    - **事实**: `compute_pending_platform_counts` 在未归档三签上汇总三组条目而非取当前 tab 条目；`all_platforms` 写死 `[Windows, Macos, Linux, Other]` 漏掉 `Android`/`Ios`。

14. **数据未就绪（加载中/出错）仍渲染 `CountBadge`，或容器标题误设 `hide_zero(true)`**（`docs/count-display.md:32-34`）
    - `crates/yezi-gpui/src/views/search/online_section.rs:299`（加载中/失败/未搜索仍渲染）
    - `crates/yezi-gpui/src/views/search/mod.rs:221`（`is_searching_local` 时仍渲染）
    - `crates/yezi-gpui/src/views/launchpad/mod.rs:766`（Spotlight 未按 `!loading && error.is_none()` 门控）
    - `crates/yezi-gpui/src/modals/collection_preview.rs:311`（未门控 loading/error 且在容器标题上误设 `.hide_zero(true)`）

15. **`StatusTag` 违规承载数字计数**（`docs/count-display.md:87`）
    - `crates/yezi-gpui/src/views/settings/affinity_privacy.rs:212-247, 372`（6 个信号计数套 `StatusTag`）
    - `crates/yezi-gpui/src/modals/app_detail/header.rs:597-599`（`StatusTag::new(format!("Forks {}", snap.forks))`）

16. **详情页资产区 `CountBadge` 与可见条目不同源**（`docs/count-display.md:45`）
    - **位置**: `crates/yezi-gpui/src/modals/app_detail/asset_list.rs:257`
    - **事实**: 传 `sorted.all_sorted.len()`，在 `show_all_assets == false` 时与下方实际展示的 `sorted.visible.len()` 不一致。

17. **叙述计数缺少量词/名词（裸数字）**（`docs/count-display.md:40`）
    - `crates/yezi-gpui/locales/zh-CN.json:1311`（`"select_top": "全选前 {{max}}"`）
    - `crates/yezi-gpui/locales/en-US.json:1233`（`"online_armed_hint": "Loaded {{count}} · Pull to load more"`）

#### 3. 通知与操作反馈规范违规（`docs/notifications.md`）

18. **在线搜索错误/空结果双重通知且错误错用 `NoticeTone::Info`**（`docs/notifications.md` 规则 2 & 规则 5）
    - **位置**: `crates/yezi-gpui/src/views/search/search_controller.rs:388-401, 544-548`
    - **事实**: 页面 `online_section.rs` 已渲染持久 `StatusBanner` / 空态提示，却同时弹全局 Toast，且网络/限流错误使用 `NoticeTone::Info`。

19. **讨论弹窗未登录态双重通知**（`docs/notifications.md` 规则 2）
    - **位置**: `crates/yezi-gpui/src/modals/launchpad_discussion.rs:554-559, 1038-1052`
    - **事实**: 弹窗顶部已持久显示登录 `StatusBanner`，点击写操作仍再弹全局 Toast。

20. **6 处 `Success` / `Info` 行内反馈未接入 `FeedbackState` 自动消失**（`docs/notifications.md:8, 19-20, 26`）
    - `crates/yezi-gpui/src/views/pending/mod.rs:50, 217-220, 270, 426-434`
    - `crates/yezi-gpui/src/views/pending/draft_form.rs:42, 416-419, 455-458, 487-490`
    - `crates/yezi-gpui/src/views/settings/network_account.rs:91, 94, 223, 262`
    - `crates/yezi-gpui/src/views/settings/affinity_privacy.rs:45, 139, 176`
    - `crates/yezi-gpui/src/views/settings/data_backup.rs:43, 97, 164, 244, 321`
    - `crates/yezi-gpui/src/views/settings/client_update_row.rs:302-305`（`UpToDate` 永久展示 `InlineNotice(Success)`）

21. **4 处手搓错误提示绕过五态合法原语**（`docs/notifications.md:3`）
    - `crates/yezi-gpui/src/views/featured/interest_picker.rs:174-181`（裸红字 `div` 替代 `InlineNotice(Error)`）
    - `crates/yezi-gpui/src/views/latest.rs:553-577` & `crates/yezi-gpui/src/views/categories.rs:912-936`（手写 `h_flex` 替代 `StatusBanner(Error)`）
    - `crates/yezi-gpui/src/modals/app_detail/readme_section.rs:72-112`（手搓 Warning 色卡片替代 `StatusBanner(Error)`）

22. **多处持久化与写操作静默吞错**（`docs/notifications.md:31`：「只在失败时反馈」）
    - `crates/yezi-gpui/src/shell/titlebar.rs:440-487`（主题/语言切换直接 `let _ = core.settings().save_setting(...)`，无回滚无错误提示）
    - `crates/yezi-gpui/src/views/settings/appearance.rs:56`、`updates_rules.rs:53`、`storage.rs:83`、`network_account.rs:183, 435, 526`、`affinity_privacy.rs:102`（均用 `let _ = s.save_setting(...)` 吞错）
    - `crates/yezi-gpui/src/modals/launchpad_discussion.rs:281-287, 389-404, 452-469`（`load_more_comments` / `toggle_comment_upvote` / `toggle_reaction` 静默丢弃 `Err`）

#### 4. 日志规范违规（`docs/logging.md`）

23. **业务代码残留禁用 `eprintln!`**（`docs/logging.md:77`）
    - **位置**: `crates/yezi-gpui/src/app_runtime.rs:58`（`eprintln!("{title}: {message}");`）

24. **非规范 `[tag]` 日志目标与 `self_update::*` 漏映射**（`docs/logging.md:35-49`）
    - `crates/yezi-gpui/src/i18n.rs:179-183` 写 `target: "i18n"`
    - `crates/yezi-gpui/src/main.rs:47` 与 `crates/yezi-gpui/src/single_instance.rs:195, 214, 232` 省略 `target: "app"`（落盘成 `[yezi]` / `[single_instance]`）
    - `crates/yezi-core/src/z_log.rs:383-458` 缺少 `"self_update"` / `self_update::*` 映射，且残留废弃 Tauri 目标 `"webview"` / `"yezi_lib::"` / `"commands::*"`

25. **`z_log` 行为偏离 `docs/logging.md` §2・§6**
    - `crates/yezi-core/src/z_log.rs:342`：`stdout_in_debug` 传 `cfg!(debug_assertions)`，release 下设置 `YEZI_LOG=debug` 不会写 `Stdout`（违背 `docs/logging.md:20-22`）。
    - `crates/yezi-core/src/z_log.rs:856-858`：`is_log_file_path` 匹配任意 `*.bak`（如 `yezi.db.bak`、`config.toml.bak`），违背 `docs/logging.md:68`「仅清理 `*.log` / `*.log.bak`」。
    - `crates/yezi-core/src/z_log.rs:977-980`：导出 zip 内 `README.txt` 写死编译期常量 `KEEP_DAYS` / `MAX_TOTAL_BYTES`，忽略运行期 `config.toml [logging]` 覆写。

#### 5. 文档与注释规范违规（`AGENTS.md`：「描述现状，不写变更史」）

26. **正式文档残留过期 Web/CSS/React 标识与错误计数**
    - `docs/adr/0035-gpui-native-frontend-architecture.md:20` 写 `AppEvent（8 个变体）`（实际为 9 个），`L39` 引用临时目录 `.scratch/gpui-migration/parity-ledger.md`。
    - `CONTEXT.md:52, 61, 72, 75, 77` 残留 `moveInToDraft`、`verified-badge-local`、`visitSeed`、`AffinityPrivacyRow`、`.status-tag`。
    - `docs/count-display.md:7-8, 16-19, 23-28, 73, 83` 残留 `--bg-acrylic-hover` / `--radius-xs` 等 CSS 变量与 `<option>` / `h3` / `textContent` / `.status-tag` / `*-count` DOM 术语。
    - `docs/notifications.md:19-22, 32, 34` 残留 `--status-*` / `--brand-*` / `--text-*` CSS 变量与 `<InlineNotice>`。
    - `README.md:40, 65` & `README.zh-CN.md:40` 引用不存在的 `Settings → Catalog`（实际位于 `Network & Data`），且 `README.md:65` 写 JSX `<LaunchpadCard>`。

27. **大量生产代码注释写成变更史、已删除 Tauri/React 基线引用或内部 Group/Issue/Spike 编号**
    - Core / Packaging / Xtask：`crates/yezi-core/src/{events.rs:1, lib.rs:51, runtime.rs:19, db/settings.rs:132, services/catalog_sync.rs:93, services/launchpad.rs:1, services/oauth.rs:6, services/system.rs:26, services/history.rs:181, icons/lanes.rs:5, icons/cache.rs:435, github/asset_fetch.rs:122, z_log.rs:296/366/918, self_update/install.rs:21}`、`packaging/windows/{installer.nsi:1, utils.nsh:1}`、`xtask/src/icons.rs:8-31`。
    - GPUI 底座 / Views / Modals：`crates/yezi-gpui/src/{app_runtime.rs:231, assets.rs:58/70, i18n.rs:538, deeplink_router.rs:1, theme/palette.rs:91, components/app_card.rs:26/35/1338, shell/main_shell.rs:20/124/133/142, shell/sidebar.rs:1, shell/titlebar.rs:1/25/347, stores/app_event.rs:1/38/41-56/76, stores/navigation.rs:35/119, stores/platform_filter.rs:8, stores/starred_store.rs:1/5, utils/mod.rs:1, utils/app_helper.rs:1/223/403/411, utils/collection_share.rs:1, utils/launchpad_submit.rs:1, utils/share_badge.rs:1, views/mod.rs:1/97/147/215/275, views/view_shell.rs:1, modals/launchpad_discussion.rs:1, modals/launchpad_submit.rs:1, modals/share_badge.rs:1}`。其中 `app_card.rs:35` 称五态（实际 6 变体）、`app_event.rs:38` 称 8 类（实际 9 变体）、`utils/app_helper.rs:403` 注释张冠李戴贴在 `format_cached_time_hhmm` 上、`services/history.rs:181` 注释与紧邻函数 `export_backup_to` 矛盾。

---

### (b) Judgement Calls（结构/打包/并发隐患 & Fowler 基线代码异味）

#### 运行时 / 打包 / 发布结构隐患
1. **Preview 自更新端点必然 404**：`config.toml:119-122` 指向 `/releases/latest/download/latest-preview*.json`，但 `.github/workflows/release-gpui.yml:289` 以 `--prerelease` 发布，GitHub `/releases/latest/` 永不解析 prerelease。
2. **Stable 发版触发与 `workflow_dispatch` 通道撕裂**：`.github/workflows/release-gpui.yml:11, 196` 仅匹配 `gpui-v*`（阻塞 `xtask` 的 `v*` 正式 tag），且 `workflow_dispatch` 下 `build` 读 `config.toml`、`publish` 读 `inputs.channel`。
3. **NSIS 维护页把 `SemverCompare` 返回码 `1`/`-1` 当版本号显示 & `/P` 误读非 HWND `$R2`**：`packaging/windows/installer.nsi:178-195, 206-208, 248`、`lang_en.nsh:10-11`、`lang_zh_cn.nsh:10-11`。
4. **Linux `.deb` 与图标路径缺陷**：`packaging/linux/deb/prerm:1-7` 在 `.desktop` 删除前执行 `update-desktop-database`（应迁至 `postrm`）；`xtask/src/bundle.rs:549, 665` 将 256×256 PNG 放进 `256x256@2/apps/yezi.png`（Freedesktop 规范要求 512×512）。
5. **异步服务与并发隐患**：
   - `services/{installer_install.rs:110, installer_download.rs:151-160, oauth.rs:51}` 与 `icons/service.rs:502, 766` 遗漏 `state.scope(...)`。
   - `crates/yezi-core/src/icons/service.rs:475-496, 618-624, 681, 748` 在 Tokio worker 线程（且多处持有 `state.db()` 锁）执行同步文件写入 `write_icon_file`。
   - `self_update/manifest.rs:188` 遇 `UnsupportedPlatform` 直接 `?` 中止端点回退；`xtask/src/release.rs:235-257` `poll_ci_completion` 无超时且吞掉 `gh` 错误。

#### Fowler 基线代码异味（Judgement Calls）
1. **Possible Duplicated Code（重复代码）**：
   - 已有 `serde_json` 与 `base64` 直接依赖，却手写 3 套 JSON 解析器（`i18n.rs:224-422`、`platform_filter.rs:252-339`、`catalog_store.rs:89-236`）与 1 套 base64 解码器（`icons/cache.rs:26-80`）。
   - `app_store.rs:2030-2116`（`apply_update` 复制 `install_app_with_options` 且漏掉 `mark_error`）、`app_store.rs:2277-2304`（`retry_download_task` 复制 `download_asset_only`）、`app_store.rs:399-403, 2732-2745`（三连主题调用未复用 `theme::apply_theme_settings`）。
   - `self_update/verify.rs:298-316` 复制 `TempFileGuard`（原在 `downloader_http.rs:154-177`）；`packaging/windows/utils.nsh:89-171` 复制 `CheckIfAppIsRunningFn`/`un.`；`xtask/src/bundle.rs:546-551, 662-667` 复制 Linux hicolor 图标表。
   - 前端大面积复制：`AppIconFrame` 路径接线（9 处）、`queue_visible_icons`（4+ 处）、Howard Hinnant 日历算法（4 处：`launchpad/sort.rs`、`installed_row.rs`、`rules_manager.rs`、`developer_profile/model.rs`）、外部打开 URL（6 处）、静态守卫源码扫描器（3 处：`theme/tests.rs`、`components/mod.rs`、`i18n.rs`）、`InstallStatus` 派生（3 处）、`now_ms`（4 处）、`is_local_library_status` / `format_bytes` / `tabular_nums` / `to_wide_null` / `platform_icon` / `host_os` / `get_app_description` / `SearchGateSlot` / `TrendGateSlot` / `StarredStore` 缓存逻辑；`favorites` / `pending` / `settings` 根容器重复了 `ViewShell` 的 `.px(24).py(20)` 双重内边距。
2. **Possible Divergent Change（发散式变化）**：
   - `stores/app_store.rs`（2,917 行）单结构体承担全站全部域逻辑；`views/pending/draft_form.rs` 手动在 3 处同步 17 个 `InputState` 字段；`modals/rules_manager.rs`（1,427 行）、`modals/app_import.rs`（1,382 行）、`modals/launchpad_discussion.rs`（1,351 行）、`views/featured/mod.rs`（1,187 行）、`views/categories.rs`（1,122 行）、`views/favorites/starred_feed.rs`（1,077 行）均混杂模型、异步编排与渲染。
3. **Possible Speculative Generality（夸夸其谈通用性 / 死代码）**：
   - 占坑桩与冗余 trait：`app_card.rs:1491`（`_touch_click`）、`app_helper.rs:420`（`_cmp_dummy`）、`app_store.rs:522`（`let _ = TOAST_MAX_QUEUE`）、`starred_store.rs:219`（`PhantomData<SearchListCache>`）、`sidebar.rs:635`（`ArrayLenExt`）、`app_import.rs:59`（`VecLenSafe`）、`app_detail/mod.rs:787`、`similar_apps.rs:200`、`profile_header.rs:447`、`repos_list.rs:497`。
   - 死入口/死字段：`main_shell.rs:21-158`（`ModalHostRenderer`）、`views/mod.rs:276-507`（230 行 `render_placeholder_view`）、`download_task_row.rs:110, 350`、`favorites/mod.rs:140`（`watch_refresh_error`）、`draft_model.rs:22`（`PresetCategorySpec`）、`client_update_row.rs:57`（`cancel_tx`）、`self_update/manifest.rs:49`（`PendingClientUpdate.sha256`）、`locales/*.json:206, 335`（`client_update.tauri_only` / `pending.pr.preview_only`）、`yezi-core/src/services/` 遗留的大量 IPC 风格 `Option<bool>` 参数。
4. **Possible Feature Envy（依恋情结）**：
   - `views/trends/mod.rs:170-178, 349-355` 整块克隆 `AppStore.enrich_cache` 修改后再整体覆写；`app_card.rs:548-585` 访问 `AppStore` 10 个内部子字段；`hero_banner.rs:141-165` 与 `shelf_card.rs:79-103` 直接拼装 `InstallStatus`；`developer_profile/` 跨弹窗调 `AppDetailModal::open_external`；`rules_manager.rs:615-618` 直接索引 `full_catalog_apps` 漏掉本地库。
5. **Possible Middle Man（中间人）**：`yezi-core/src/services/icons.rs:1-24`、`utils/collection_share.rs:14-20`、`stores/icon_store.rs:30-32`、`components/app_card.rs:1487-1489`。
6. **Possible Data Clumps（数据泥团）**：9 处以 `#[allow(clippy::too_many_arguments)]` 压制的 8–10 参数函数（`markdown_view.rs:326`、`selectors.rs:685`、`search_store.rs:172`、`app_detail/header.rs:74`、`repos_list.rs:173`、`search_controller.rs:113`、`readme_section.rs:58`、`launchpad_discussion.rs:703`、`installed_row.rs:411`）。
7. **Possible Primitive Obsession & Mysterious Name**：
   - `models.rs:281-301` & `download_store.rs:291-400` 用 `String` 反复 switch 7 种下载状态；`draft_form.rs:317` 用裸 `char`（`'b'`/`'c'`）表示折叠段；`platform_filter.rs:58` 硬编码中文 `"其他"` 泄漏到英文 UI；`app_store.rs:1561` 硬编码英文 `"forge {forge} is not supported"`；`installed/mod.rs:129, 445, 568, 811` 生产点击回调调用名为 `set_search_query_for_test` 的方法；`featured/feedback_menu.rs:70` 所有卡片共用静态 `.id("featured-feedback-menu-wrap")`；`launchpad_submit.rs:475 vs 505` 英文自荐语超长计数器未变红。

#### Standards 维度已核实合规项
- `crates/yezi-gpui` 零 `reqwest` 依赖、零远端图片直连（ADR-0025 静态守卫生效）；
- `crates/yezi-core/src/`、`views/`、`modals/` 零 `println!`/`eprintln!`/`dbg!`，零 `tracing`/`sentry` 直接依赖；
- 无硬编码色值（仅 `palette.rs` 真源 + D4 允许的 GitHub 语言色映射）；
- `CountBadge`/`CountLabel` 尺寸、颜色、`tabular-nums`、`hide_zero`、`999+` 符合规范；`ToastStore`/`FeedbackState` 四档色值与时长设计符合规范；
- `ui_prefs` 与 `user_settings` 及备份导入导出物理隔离。

---

## Spec

### Group 1：`gpui-01-core-decoupling`

#### (a) Missing / Partial
1. **[High] `gpui-baseline` Git 标签不存在**（`map.md:40`、Issue 01 AC「标签 `gpui-baseline` 存在」）
   - `git show-ref` 中无 `refs/tags/gpui-baseline`，所有 `git show gpui-baseline:src/...` 均失败；且 `parity-ledger.md:3` 记录基线为 `3ce119d`，而实际 `git merge-base main gpui` 为 `b982078`。
2. **[Medium] 自更新基线夹具测试未做正向验签**（Issue 05 AC #3）
   - `crates/yezi-core/src/self_update/tests.rs:387-432` 仅用 `b"placeholder-bytes"` 断言验签失败，CI 未对真实 Tauri 签名载荷做过 `Ok(())` 回归验证。
3. **[Medium] `Platform` 枚举与 `AppError::NotFound` 未使用；`get_confirmed_icons_batch` 混返本地路径与远端 URL**（Issue 03 L40, L44）
   - `models.rs:544-576` 的 `Platform` 在 `yezi-core` 零使用；`error.rs:31` 的 `NotFound` 零构造；`icons/confirmed.rs:107-143` 在同一 `String` 中混返磁盘路径与 `https://` URL。
4. **[Low]** `EventRecorder`/`collect_for` 仅 `#[cfg(test)]` 无 `test-support` feature（Issue 02 L27，`events.rs:89-103`）；`builtin-alternatives.json` 未包含在纯重命名提交 `53b3281` 中（`parity-ledger.md:30`）；`CoreEvent::DownloadProgress` 包裹 `DownloadProgressPayload` 而非 `spec.md:44` 的 `DownloadProgressEvent`。

#### (b) Scope Creep
- **[Low]** `services/facades.rs:573-575, 878-880` 额外提供 `export_raw_backup_to` 与 `ui_prefs_remove`；`.gitignore:4-60` 残留 Node/Vite/Vitest 忽略项。

#### (c) Incorrect Implementations
1. **[High] `CoreRuntime::bootstrap` 存在 `Arc<AppState>` 强引用环，永久泄漏后台任务、`AppState` 与 SQLite 句柄**（Issue 02 L8, L46）
   - `crates/yezi-core/src/runtime.rs:390-404`：`auth_rx` 任务捕获强引用 `Arc<AppState>`，而 `AppState` → `RuntimeSignals` → `auth_tx`/`quota_tx` 保持通道打开，Drop `CoreRuntime` 永不终止两后台任务，也不关闭 `yezi.db`。
2. **[High] `DownloadRegistry::snapshot()` 让已完成/失败的 `install_app` 永远卡在 `"installing"`，滞后重同步时被复活**（`spec.md:51`、Issue 02 L26, L46）
   - `crates/yezi-core/src/services/installer_install.rs:133-300` 成功与错误退出均未更新 `DownloadRegistry` 终态，`models.rs:295-300` 的 `is_terminal()` 不含 `"installing"`，致永不淘汰且 `RecvError::Lagged` 重同步时复活为活跃安装。
3. **[High] `install_app`、`download_asset`、`oauth_device_poll` 遗漏 `state.scope(...)`，静默丢失 401 登出与限流事件**（`spec.md:52`、Issue 02 L29-L31）
   - `services/installer_install.rs:110-116`、`services/installer_download.rs:207, 230`、`services/oauth.rs:51`。
4. **[Medium] `CoreRuntime::bootstrap` 在 `init_standalone` 之后执行 `z_log::prune`，可删掉已打开的过期 `yezi.log`**（Issue 04 L28, L31）
   - `crates/yezi-core/src/runtime.rs:261-270` & `z_log.rs:869-915`：超过 14 天未启动时，Unix 会删除已打开文件致全会话写入孤儿 inode，Windows 则因共享锁删除失败。
5. **[Medium] `z_log` 轮转失败将永久停写日志或截断未归档日志**（Issue 04 L28）
   - `crates/yezi-core/src/z_log.rs:95-143, 193-205`：忽略 `rename` 失败后直接 `truncate(true)`，且重开失败后 `inner.file` 永久保持 `None` 永不重试。
6. **[Medium] `self_update::check_for_update_with` 遇 `UnsupportedPlatform` 中止多端点回退**（Issue 05 L28）
   - `crates/yezi-core/src/self_update/manifest.rs:188`。
7. **[Medium] `external_config_candidates()` 写死 `AppConfig::default()` (`preview`) 而非 `&compiled.app`**（Issue 02 L33-L34）
   - `crates/yezi-core/src/config/mod.rs:60-69`。
8. **[Low]** `z_log` 导出 `README.txt` 硬编码常量而非 `config.logging`（`z_log.rs:977-980`）；`background_tasks: false` 下直接调 `notify_auth_expired`/`notify_rate_limit` 静默空转；`IconLane` 世代计数器（`icons/lanes.rs:14-17`）与 `CLI_DEEP_LINK_SLOT`（`services/system.rs:27`）仍为进程全局静态。

---

### Group 2：`gpui-02-design-system-and-shell`

#### (a) Missing / Partial
1. **[Medium] `ui_font_fallbacks()` CJK 字体回退栈定义且测试，但从未接入运行期 UI**（Issue 02 §3）
   - `crates/yezi-gpui/src/theme/scale.rs:57-64` 仅在 `theme/tests.rs:452` 被调用。
2. **[Medium] `AppIcon` / `AppIconFrame` 忽略单应用 `icon_bg`**（Issue 04 §3）
   - `components/app_icon.rs:425-438` 无 `icon_bg` 属性，`components/app_card.rs:642-657` 始终渲染默认灰底。
3. **[Low]** 冷启动进入收藏页前 `sidebar_favorites_count` 漏计未收录收藏（`stores/app_store.rs:292-388`）；`AppCard::bind_app_store` 不默认接 `on_move_in` 且 `FeaturedCard` 省略多个次级标签/操作（`components/app_card.rs:764, 1150-1235`）；启动 `Locale` 未同步读库致英文用户首帧闪中文（`main.rs:78`）；`AppCard` 图标框为 `36×36` vs Issue 06 文案 `40×40`（`36px` 对齐基线）。

#### (b) Scope Creep
- `AppEvent::ViewNearBottom` 为第 9 变体（Issue 05 规定 8 个）；`CatalogStore::current_search_id`（`stores/catalog_store.rs:250`）为死字段。

#### (c) Incorrect Implementations
1. **[Critical] `ToastStore` 未被 `MainShellView` 观察——Toast 永不自动消失，点关闭 `X` 也不消失**（Issue 04 §2、`docs/notifications.md`）
   - `components/feedback.rs:173-304` `ToastLayer` 是 `RenderOnce`，`shell/main_shell.rs:77-97` 仅观察 `app_store`/`sidebar`/`modal_host`，全仓无任何视图观察 `ToastStore`。
2. **[Critical] 自定义标题栏窗口拖拽在 macOS 与 Linux（X11/Wayland）完全失效**（`spec.md` §3、Issue 01 Spike 3、Issue 06 §1）
   - `shell/titlebar.rs:650-781` 仅设 `.window_control_area(WindowControlArea::Drag)`，全仓零次调用 `window.start_window_move()`；锁定版 `gpui-pre-0.3.15` 在 macOS/Linux 上 `on_hit_test_window_control` 为空实现。
3. **[High] Linux 标题栏关闭按钮 `X` 绕过 `persist_main_window_size`**（`spec.md` §3、Issue 01 §3）
   - `shell/titlebar.rs:1045-1047` 调用 `window.remove_window()`，而 `gpui-pre` 的 `remove_window()` 不触发 `on_window_should_close`（`window.rs:98-101`）。
4. **[High] `DownloadStore` 在安装/更新/批量更新/取消未校验门禁后永久卡在活跃态**（Issue 05 §4、Issue 06 §3）
   - `stores/app_store.rs:1414-1466, 2040-2234, 823` + `stores/download_store.rs:225-230`：安装/更新成功不标完成，`apply_update`/`batch_update_all` 失败不调 `mark_error`，`cancel_install_confirm` 调 `dismiss_task` 对活跃任务是空操作，致卡片永久禁用显示「安装中...」。
5. **[High] `IconStore` 与 `AssetImageCache` 未被壳层或任何列表视图观察——异步图标与侧栏头像不自动重绘**（Issue 04 §3、Issue 06 §2）
   - `shell/main_shell.rs:77-96`、`shell/sidebar.rs:74-81`、`views/view_shell.rs:101-116` 均未观察二者的 `cx.notify()`。
6. **[High] `AppIcon` 忽略 `IconStore.url_to_path`，命中 URL 缓存但缺 `entries[app_id]` 时永远卡在首字母徽章**（Issue 04 §3）
   - `components/app_icon.rs:263-269` 从不查 `cached_path_for_url(url)`，而 `stores/icon_store.rs:381-386` 见 `url_to_path` 命中便拒绝重拉。
7. **[High] `TitleBar` 用 `cx.subscribe_in` 而非 `cx.observe_in` 监听 `AppStore`，致搜索框与启动语言失步**（`spec.md` §3、Issue 06 §1）
   - `shell/titlebar.rs:144-156` 仅响应 `AppEvent`，忽略 `AppStore::cx.notify()`。
8. **[Medium] `resolve_installed_platform_rows` 在目录项 `platforms` 为空时漏掉宿主回退，致平台筛选穿透**（Issue 05 §3）
   - `stores/selectors.rs:585-596` 返回空 `vec![]`（`Loading`）而非 `infer_installed_fallback_platforms`。
9. **[Medium] `InstallActionButton`「启动」模式在 `AppCard::bind_app_store` 下是死代码**（Issue 06 §3）
   - `components/app_card.rs:226-239, 574-576`：全仓零处调用 `.can_launch(true)`。
10. **[Medium] `TitleBar` 切换主题/语言吞掉保存错误**（`docs/notifications.md` 规则 1）：`shell/titlebar.rs:440-487`。
11. **[Medium] `ViewShell::on_scroll` 距底 `<= 320px` 时每次滚轮触发全站 `AppStore::cx.notify()` 重绘风暴**（Issue 06 §4）：`views/view_shell.rs:200-213` → `stores/app_store.rs:687-690`。

---

### Group 3：`gpui-03-discovery-views`

#### (a) Missing / Partial
1. **[Medium] `TrendsView` & `LaunchpadView` 离线快照 `stale == true` 横幅缺少「刷新/重新获取」按钮**（Issue 04 §2、Issue 05 §1）
   - `views/trends/mod.rs:621-624`、`views/launchpad/mod.rs:630-633`。
2. **[Medium] `LaunchpadView` 深链 `launchpad_focus_id` 只高亮不滚动定位目标卡片**（Issue 05 §4）
   - `views/launchpad/mod.rs:203-236`。
3. **[Medium] `TrendsView` 缺少标题 `<CountBadge>`、分类筛选 UI、`AppRowList` 虚拟化，且裸行缺少打开详情/作者主页/收藏按钮**（`spec.md` §1・§4、Issue 04 §1-§3）
   - `views/trends/mod.rs:459-506, 577-593, 680-690`、`views/trends/trend_card.rs:244-454`。
4. **[Medium] `SearchResultsView` 非空平台子集筛空本地结果时未渲染 `FilterEmptyState`**（`spec.md` §2）
   - `views/search/mod.rs:131, 144-163, 226-239`。
5. **[Low]** `CategoriesView` 大厅用 4+4+2 留 2 空槽而非基线 12 栅格 Bento（2+4+4）（`views/categories.rs:486-491`）；`LaunchpadView` 用 4 列 `FeaturedCardGrid::Standard` 而非 `minmax(320px, 1fr)`（`views/launchpad/mod.rs:769-770`）；`recent_views_mask` 键名 `ui.recent.views_mask` vs Issue 01 文档 `ui.featured.recent_views_mask`。
6. **[Medium] 验收测试覆盖缺口**：Issue 02/04/05 的 headless 测试未调用 `trigger_online_search`/`load_more_online`，未在 `VisualTestContext` 渲染 `TrendsView`/`LaunchpadView`，未测旧 `board_gen` 丢弃、4 种错误横幅或 Spotlight `StatusTag`。

#### (b) Scope Creep
- 无越界业务功能；少量支撑基础设施（`move_in_to_draft`、`RepoEnrichCache`、`ViewNearBottom`、i18n 键）超出单 Issue 文件白名单。

#### (c) Incorrect Implementations
1. **[CRITICAL — 运行时 Panic] 每次在线搜索成功与翻页必然触发 `Entity<AppStore>` 重入借用崩溃**（Issue 02 §3）
   - `crates/yezi-gpui/src/views/search/search_controller.rs:235-237, 302, 326-328, 385-387, 476-478, 492, 537-539` & `48-49`：在 `spawn_core_with` 持有 `&mut AppStore` 期间经 `AppStore::try_global(cx)` 再调用 `app_store.read(cx)`，GPUI 直接 panic。
2. **[High] `TrendsView` 与 `LaunchpadView` 图标门控绑定本地 UI 计数，与 `yezi-core` `IconLane` 原子计数永久漂移，导致流式图标全部被拒收**（`spec.md` §2、Issue 04 §2、Issue 05 §1）
   - `views/trends/mod.rs:152-160, 182-183, 316-318`、`views/launchpad/mod.rs:101-107, 119-120` vs `stores/icon_store.rs:524-531, 547-552`。
3. **[High] `LaunchpadCard` 的 `InstallActionButton` 漏接 `.on_open_detail(...)`，Detail/Managed 点击完全无响应并吞掉卡片点击**（`spec.md` §4、Issue 05 §3）
   - `views/launchpad/launchpad_card.rs:655-680` & `components/app_card.rs:299-317`。
4. **[High] `TrendsView` 富化后 `AppCard` 漏接 `.on_move_in(...)` 且未做 `annotate_is_cataloged`，富化完成后「移入收录」按钮消失**（Issue 04 §3）
   - `views/trends/trend_card.rs:150-160`、`views/trends/trend_session.rs:272`。
5. **[High] `TrendsView` 与 `LaunchpadView` 调用 `lazy_backfill_platforms` 后结果被丢弃，从未回填到两视图**（`spec.md` §2、Issue 04/05）
   - `views/trends/mod.rs:377-379`、`views/launchpad/mod.rs:185-187`、`stores/app_store.rs:976-986`。
6. **[High] `TrendsView` 与 `LaunchpadView` 离页清理为死代码，二次进入侧栏平台计数失效且加载期上报假全 0**（`spec.md` §2、Issue 04/05）
   - `views/trends/mod.rs:101-104, 192, 414-442, 546`、`views/launchpad/mod.rs:76-79, 378-416, 516`。
7. **[High] `TrendsView` & `LaunchpadView` `FilterEmptyState::new` 位置参数错位**（`spec.md` §2）
   - `views/trends/mod.rs:667-676`、`views/launchpad/mod.rs:676-685`。
8. **[High] `LaunchpadCard` 漏传 `entry.summary.core.icon` 且 `queue_assembled_row_icons` 跳过本地路径，致已落盘广场图标回退首字母**（`spec.md` §2）
   - `views/launchpad/launchpad_card.rs:234-238`、`views/launchpad/mod.rs:188-200`、`stores/icon_store.rs:887-889`。
9. **[High] `TrendsView` 裸行渲染不存在的 i18n 键 `"app_card.watch_active"` / `"app_card.watch_inactive"`**（Issue 04 §3）
   - `views/trends/trend_card.rs:376-383`（合法键为 `"app.watch_*"`）。
10. **[Medium] `RecentStrip` 会话期永不刷新**（Issue 01 §4）：`stores/app_store.rs:1191-1207` `reload_recent_views` 零调用，`modals/app_detail/mod.rs:504-528` 与 `views/featured/mod.rs:271-283` 均未刷新。
11. **[Medium] 在线搜索 L2 缓存破坏排序、无 SWR 预绘、第 2 页起跳过 L2、翻页未更新 `IconStore` 搜索门控**（Issue 02 §1・§3）：`views/search/search_controller.rs:249-266, 281-330, 433-501`。
12. **[Medium] 顶栏本地搜索报错后永久锁死「正在搜索本地」，且同词回车清空在线结果**（Issue 02 §1-§2）：`shell/titlebar.rs:384-390, 422-436`。
13. **[Medium] `CategoriesView` 同分类重入不恢复侧栏计数、离页不回大厅、大厅图标预排队是死代码**（Issue 03 §2）：`views/categories.rs:228-235, 337, 385-462`。
14. **[Medium] `LaunchpadCard` 与广场状态多处缺陷**：`launchpad_card.rs:314-319` 把 tooltip 文案直接拼成可见文本；`L259-264` 缺本地收录黄标；`feed_state.rs:96-119` 同步脉冲时丢弃 `discussion_node_id`；`launchpad/mod.rs:76-79` 未订阅 `AppEvent::OAuthChanged`。

---

### Group 4：`gpui-04-management-and-settings`

#### (a) Missing / Partial
1. **[Medium] `InstalledView` 筛选签为 `Downloads` 而非 Spec 的「已隐藏」签及隐藏应用平台分布上报**（`spec.md:15`、Issue 01 L23-L24 vs 基线 `downloads`）：`views/installed/manage_model.rs:8-15`、`views/installed/mod.rs:163-173`。
2. **[Medium] `DownloadTaskRow` 缺 SHA-256「校验中」阶段态；`ChangelogDrawer` 纯文本截断前 40 行且无滚动**（Issue 01 L31, L36）：`download_task_row.rs:37-91`、`changelog_drawer.rs:31-41, 99-109`。
3. **[High] `StarredFeed` 卡片缺失「移入收录」(`on_move_in`)、冷启动不读 L2 SQLite 缓存、未驱动 `IconStore` `starred` 门控、缺「一键收藏已收录」工具栏**（Issue 02 L8, L32-L33）：`views/favorites/starred_feed.rs:219-261, 367-390, 742-754, 894-933`；另 `views/favorites/mod.rs:193, 579-613` 有提醒时不自动落「关注」签且「关注」签无合集分享按钮。
4. **[High] `PendingView` 已归档条目无「删除」按钮；`DraftForm` 漏渲染 `publishers`/`category_name` 输入框、`identifiers` 误用单行输入、缺脏态保护、左栏无平台标识**（Issue 03 L26-L38）：`views/pending/mod.rs:440-523`、`draft_form.rs:50-123, 846-907`、`list_column.rs:76-111`。
5. **[High] `SettingsView` 多处规格项缺失**：
   - `updates_rules.rs:149-154, 242-253`：缺少 `UpdateFrequency::Daily`；规则管理按钮缺 `<CountBadge>`（Issue 04 L30-L31）。
   - `affinity_privacy.rs:212-247`：13 项隐私看板字段漏渲染 7 项（`viewed_count`、`search_query_count`、`interest_seeds`、`feedback_count`、`top_categories`、`top_languages`、`last_synced_at`，Issue 04 L45）。
   - `oauth_account_card.rs:350` 仅展示 `github.com` 配额；`network_account.rs:488-545` 清单源配置未入高级折叠区且缺「重置默认」与取消按钮（Issue 04 L40, L43）。
   - `client_update_row.rs:57, 191-192, 391-471`：无下载取消按钮（`cancel_tx` 死字段）。

#### (b) Scope Creep
- **[Medium]** `views/favorites/mod.rs:383-400` 给 `Star 同步` Tab 挂角标，违背 Issue 02 L21（「无静态总数角标」）与 `docs/count-display.md:70`。

#### (c) Incorrect Implementations
1. **[CRITICAL] 下载管理任务状态机损毁：安装/更新永卡活跃态，用户取消下载被覆写为 `Error`**（Issue 01 L30-L32）：`stores/app_store.rs:822-824, 1413-1463, 1510-1512, 2069-2233, 2296-2298`。
2. **[CRITICAL] `FavoritesView` 收藏/关注 Tab 角标显示未筛选总数**（`spec.md:25-26`、Issue 02 L21-L22）：`views/favorites/mod.rs:389-392`。
3. **[CRITICAL] `FavoritesView`「关注」签 0/6 平台全不选时渲染完全空白**（`spec.md:28`、Issue 02 L26）：`views/favorites/mod.rs:404, 522-538`（且有搜索词+0/6 时误报搜索无结果）。
4. **[CRITICAL] `FavoritesView`「刷新关注」按钮点击一次后永久锁死禁用**（Issue 02 L22）：`views/favorites/mod.rs:175-178, 357, 627-633` 仅在 `CatalogSynced` 复位 `refreshing_watched`，而 `refresh_watched_updates` 永不发该事件。
5. **[CRITICAL] `PendingDraftForm::handle_autofill` 不更新 `InputState`——自动补全不可见且点保存瞬间被覆写清空**（Issue 03 L30）：`views/pending/draft_form.rs:373-434, 266-315`。
6. **[CRITICAL] `PendingDraftForm::handle_collect_local` 并发竞态派发 `save_custom_app` 与 `collect_local_app`**（Issue 03 L34）：`views/pending/draft_form.rs:483-486`。
7. **[CRITICAL] 非 GitHub 托管源（Codeberg / Gitea / GitLab）草稿永远 `id_mismatch` 失败，且 `load_item` 重置托管源为 `GitHub`**（Issue 03 L30）：`views/pending/draft_model.rs:165-168`、`draft_form.rs:210-216`。
8. **[CRITICAL] 设置页深链锚点滚动（`#settings-account`、`#settings-affinity`）完全失效**（`spec.md:18`、Issue 04 L22）：`views/view_shell.rs:176-179` 先切视图再渲染 `views/settings/mod.rs:143-188`，后者在 `render` 内写 `scroll_offset` 永不被消费（且未清页内搜索词、在 `render` 中 mutate store）。
9. **[CRITICAL] `ClientUpdateRow` 下载进度回调为空 `|_| {}`，进度永远停在 `0%`**（Issue 04 L32）：`views/settings/client_update_row.rs:193, 205`（且所有失败文案错用 `check_failed`，安装交接直接 `std::process::exit(0)`）。
10. **[High] 其余 7 项高危逻辑/事件故障**：
    - `InstalledView` 离页未清 `last_reported_counts` 致二次进入侧栏计数失效（`views/installed/mod.rs:156-217`）；
    - `StarredFeed` 在「收藏」「关注」签滚到底时偷跑在线分页，违背 ADR-0019（`views/favorites/starred_feed.rs:126-128`）；
    - `PendingView` `partition_pending_entries` 漏 `Android`/`Ios`（`draft_model.rs:245-252`），且 `initial_bucket_picked` 过早锁定、删除/迁移后 `selected_id` 悬空、`is_new_draft_mode` 卡死、乐观成功提示被事件擦除（`views/pending/mod.rs:80, 128-132, 198, 426-434, 538-556`）；
    - `OAuthAccountCard` `slow_down` 退避在下次轮询被丢弃、忽略 `expires_in`、登录/登出未发 `AppEvent::OAuthChanged` 且登录成功缺 Toast（`oauth_account_card.rs:134-331`）；
    - 手动 `sync_catalog(true)` 未发 `AppEvent::CatalogSynced` / `CustomAppsChanged`（`network_account.rs:260-266`）；
    - `StorageSection` / `NetworkAccountSection` / `AffinityPrivacySection` 未响应 `DataImported` / `AffinityUpdated`（且画像同步/清空反馈未发 `AffinityUpdated`）。
11. **[Medium/Low]** `ViewFocus::Updates`（`installed/mod.rs:143-154`）与 `ResetPlatformFilter`（`favorites/mod.rs:165-170`）清空 `search_query` 未清空 `InputState`；`InlineVersionEditor` 不响应 `Esc`（`inline_version_editor.rs:48-57`）；`StarredFeed` L2 恢复 `max_page` 循环内增量计算错判 `has_more`（`starred_feed.rs:494-510`）；`AppearanceSection` 丢弃 `save_setting` 返回值致行内错误死代码（`appearance.rs:53-59`）；`DataBackupSection` 按钮忙态未禁用（`data_backup.rs:404-498`）；`StorageSection::open_dir` 吞错。

---

### Group 5：`gpui-05-modals-and-rich-flows`

#### (a) Missing / Partial
1. **[Medium] `ModalHost` 未拦截背景滚轮也未实现 `Tab` / `Shift+Tab` 焦点循环陷阱**（`spec.md` §1・§3、Issue 01 §1）：`modals/modal_host.rs:433-485`。
2. **[Medium] `DeveloperProfileModal` 缺少「排除归档 (`is_archived`)」筛选**（Issue 03 §1・§3）：`modals/developer_profile/model.rs:30-36, 127-188`、`repos_list.rs:378-438`。
3. **[Medium] `AppImportModal` 未展示 `catalog_version`，且「管理自定义扫描路径」未定位存储分组并绕过 `AppStore::navigate`**（Issue 04 §1）：`modals/app_import.rs:409-418, 869-884, 1083-1092`。
4. **[Medium] `CollectionPreviewModal` 未展示应用版本；`CollectionShareModal` 无法从全目录勾选**（Issue 05 §4）：`modals/collection_preview.rs:477-530`、`modals/collection_share.rs:65-79`。
5. **[Medium] Windows 命名管道客户端读写 ACK 无 2 秒超时**（Issue 06 §1）：`single_instance.rs:532-605` 同步 `WriteFile`/`ReadFile` 无超时。
6. **[Low] 验收记录/测试缺口**：Issue 06 缺少 `preview` 不改写注册表的 Windows 手测 `## Comments`；Issue 02 测试未测 `cycle_icon`；Issue 05 测试未测评论/顶帖及勾选后实际入队安装。

#### (b) Scope Creep
- 无越界变更。

#### (c) Incorrect Implementations
1. **[CRITICAL — 运行时 Panic] `LaunchpadDiscussionModal::send_comment` 与 `LaunchpadSubmitModal::run_preflight` 在 GPUI 执行器上直接 `.await` Tokio/reqwest 异步调用**（Issue 05 §1-§2）
   - `crates/yezi-gpui/src/modals/launchpad_discussion.rs:502-513`、`crates/yezi-gpui/src/modals/launchpad_submit.rs:188-195` 未走 `app_runtime::spawn_core`，触发网络请求时直接因无 Tokio reactor 而 panic。
2. **[CRITICAL — 功能失效] `yezi://search?q=...` 深链既不更新顶栏搜索框也不触发本地搜索**（Issue 06 §4.3）
   - `deeplink_router.rs:108-112` + `stores/app_store.rs:1002-1019` + `shell/titlebar.rs:144-156` + `views/search/mod.rs:38-82, 132`。
3. **[High] `LaunchpadDiscussionModal::markdown_repo_context` 将 `"main"` 误传作 `forge_host`**（Issue 05 §1）
   - `modals/launchpad_discussion.rs:239-245`：所有相对图片与相对链接解析为无效 `https://main/...`。
4. **[High] `ModalShell` 静态滚体 `ElementId` 堆叠冲突 + 页脚占位 `flex_1()` 挤压 7 个弹窗的自定义 Footer**（Issue 01 §1-§2）
   - `modals/modal_shell.rs:274, 287-309`：硬编码 `.id("yezi-modal-shell-body")`，且 `footer_notice == None` 时仍插入空 `flex_1()` 与 7 个弹窗的 `.w_full()` 页脚冲突。
5. **[High] `AppDetailModal::switch_app` 破坏原地切换，整弹窗重建并双倍发请求**（Issue 02 §1）
   - `modals/app_detail/mod.rs:266-294` + `modals/modal_host.rs:217-228`。
6. **[High] `CollectionPreviewModal` 未观察 `AppStore`，安装开始/完成后弹窗内状态永不更新**（Issue 05 §4）
   - `modals/collection_preview.rs:61-84`。
7. **[Medium] `AppDetailModal` 顶栏 `is_cataloged` 误走 fail-open 且忽略 `icon_cycle.is_cataloged` / `is_fallback`**（Issue 02 §2）：`modals/app_detail/header.rs:97, 101, 136`。
8. **[Medium] 4 个弹窗漏传 `.remote_url_hint(...)` 且未观察 `IconStore`**（Issue 04/05）：`app_import.rs:941-945`、`rules_manager.rs:977-980, 1136-1139`、`collection_share.rs:434-436`、`collection_preview.rs:467-469`。
9. **[Medium] `ShareBadgeModal` 误判 `ShareBadgeKind` 并在 `Render::render` 内同步修改 `AssetImageCache`**（Issue 05 §3）：`modals/share_badge.rs:67-71, 142-143`。
10. **[Medium/Low]** 6 处未本地化硬编码文案及 `app_import.rs:546` 空闲态重新扫描 tooltip 错用 `"import_modal.scanning"`；`launchpad_discussion.rs:561-568` 绕过 `navigate_with_focus`；`developer_profile/mod.rs:279-290` 叠开第二个 `AppDetailModal`；`rules_manager.rs:552-591` 隐藏规则异步完成前即关闭清空表单；`single_instance.rs:170-177, 435-518` Windows `Drop` 不唤醒阻塞 `ConnectNamedPipe`。

---

### Group 6：`gpui-06-packaging-cutover-and-verification`

#### (a) Missing / Partial
1. **[High] Issue 04 标为 `done` 且 AC 4 勾选 `[x]`，但 `map.md` §6 缺失 4 项必录基准/冒烟数据**（Issue 04 §4 & AC 4、`spec.md` §3）
   - `.scratch/gpui-migration/map.md:103-114` 仅有 Windows 体积/冷启/RSS（其中 RSS `91.82–126.17 MiB` 超出 `<= 80 MB` 目标 `+11.82~46.17 MiB`），缺失：① 同机 Tauri v0.2.4 基准对比；② 400 行列表与精选网格滚动帧率；③ macOS/Linux 实测数据；④ 覆盖矩阵逐项冒烟签收结果。
2. **[High] Issue 01 与 Issue 02 标为 `Status: done`，但各自一半验收条件仍未勾选 `[ ]`**
   - `issues/01-native-bundling-windows-macos-linux.md:3, 37-38`（2/5 未勾：三平台实装卸载验证）
   - `issues/02-ci-cd-and-release-pipeline-migration.md:3, 36-37`（2/4 未勾：`actionlint` 校验与 `workflow_dispatch` 演练）
3. **[Medium] Issue 03 AC 1 未在 `stable` 通道跑 bootstrap，且未测真实 `v9 → v10` 迁移与双向启动**
   - `crates/yezi-core/tests/tauri_upgrade_bridge.rs:19-25` 运行在编译锁定 `preview` 通道下，且夹具已是 `user_version = 10`。
4. **[Medium] `parity-ledger.md` §5 有 3 个 `done` 测试项无任何对应 Rust 测试**（`map.md:43`、Issue 04 AC 2）
   - `.scratch/gpui-migration/parity-ledger.md:471, 472, 475`（第 150、151、154 行：`SearchResultsView.online-more`、`useOnlinePullToLoadMore`、`TrendsView.localBadge` 仅指向不含对应测试的生产源码文件）。
5. **[Low]** `xtask/src/icons.rs:8-10, 161-167` `--svg-only` 仅校验不写出 SVG，与注释不符。

#### (b) Scope Creep
- **[Low]** 提交 `066d2c7` 补跑 `cargo fmt` 修改了 53 个 `crates/yezi-gpui/src/**` 文件（无行为变更，但超出 Group 6 文件白名单）；Windows NSIS 默认开启了 Tauri v0.2.4 没有的 `MUI_PAGE_LICENSE` 页（`xtask/src/bundle.rs:149-151`）；`packaging/icons/{android,ios}/` 残留 39 个未使用移动端图标。

#### (c) Incorrect Implementations
1. **[CRITICAL] Preview 自更新端点因 GitHub `/releases/latest/` 不解析 `--prerelease` 必然 404**（`spec.md` §1・§3、Issue 02 §3、Issue 04 §4）
   - `config.toml:119-122` & `crates/yezi-core/src/config/schema.rs:498-503` vs `.github/workflows/release-gpui.yml:286-306`。
2. **[CRITICAL] Windows NSIS `MANUFACTURER`（`superMC` vs Tauri v0.2.4 的 `yezi`）不匹配，破坏 Tauri → GPUI 覆盖升级身份**（Issue 01 §2、Issue 03 §2）
   - `main:src-tauri/tauri.conf.json` 省略 `bundle.publisher`，`tauri-bundler` v2 从 `com.yezi.app` 提取 `"yezi"` 写入 `HKCU\Software\yezi\YeZi`；`xtask/src/workspace.rs:7` + `xtask/src/bundle.rs:143` + `packaging/windows/installer.nsi:31, 92-93, 286-291, 583-587` 改为 `HKCU\Software\superMC\YeZi`，导致自定义目录用户重复安装、`PageLeaveReinstall` 拼出损坏 `_?=` 参数、旧注册表键孤留。
3. **[CRITICAL] Windows NSIS `preview` 卸载器误删稳定版 `com.yezi.app` 用户数据而非 `com.yezi.app.preview`**（`map.md` §3.3、`spec.md` §1(2)）
   - `xtask/src/bundle.rs:156` + `packaging/windows/installer.nsi:573-574`。
4. **[High] `release-gpui.yml` 的 `channel: stable` 拒绝 `v*` tag 且无防护阻止 `preview` 二进制发布到 `stable` (`--latest`)**（Issue 02 §3、Issue 03 §4）
   - `.github/workflows/release-gpui.yml:18-25, 105-106, 187-214, 286-290`。
5. **[High] Windows NSIS 维护页打印 `SemverCompare` 返回码 `1` / `-1` 而非已装版本号**（Issue 01 §3）
   - `packaging/windows/installer.nsi:170-195`、`packaging/windows/lang_en.nsh:10-11`、`packaging/windows/lang_zh_cn.nsh:10-11`。
6. **[Medium] Windows NSIS 被动升级 `taskkill` 后未复检进程退出**（Issue 01 §3）
   - `packaging/windows/utils.nsh:102-112, 147-156`。
7. **[Medium] Linux hicolor 图标路径错配**：`xtask/src/bundle.rs:549, 665` 将 256×256 PNG 放进 `256x256@2/apps/yezi.png`。
8. **[Medium] `tauri_v0_2_4_sanitized.{sql,db}` 与 `ADR-0035` 掩盖了 `main` 与 `gpui` 的 `user_version = 10` 迁移号冲突**（Issue 03 §1、Issue 04 §1）
   - 真实 Tauri v0.2.4 (`3ce119d`) 为 `user_version = 9`（无 `install_scope`）；`main` (`df4630d`) 升 `v10` 加 `install_scope`，`gpui` 独立升 `v10` 建 `ui_prefs`；夹具（`crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.sql:1, 11, 274`）却混用 `v10` + `install_scope` 并标称 `3ce119d`，跳过了真实 `v9 → v10` 迁移验证，且 `ADR-0035:34` 表述不实。
9. **[Low]** `README.md:14, 38, 122` & `README.zh-CN.md:14, 38, 122` 对 macOS 是「仅源码构建」还是「提供未签名 `.app/.dmg` 产物」前后矛盾；`.scratch/gpui-migration/map.md:3, 43` 仍写 `Planning Complete` 与 `165 个` 基线测试（实际 158 个）。

---

## 总结

- **Standards**: 共 **39** 项发现（27 项硬违规 + 5 项运行时/打包结构隐患 + 7 类 Fowler 代码异味），最严重问题：Preview 通道 Windows NSIS 卸载器无条件删除稳定版 `com.yezi.app` 用户数据（`xtask/src/bundle.rs:156`、`packaging/windows/installer.nsi:573-574`）。
- **Spec**: 跨越 Groups 1–6 共 **85** 项发现（29 项缺失/部分实现 + 5 项范围蔓延 + 51 项实现缺陷，含 18 项 Critical 级运行时 Panic / 核心主流程失效 / 破坏升级与自更新缺陷），最严重问题：在线搜索必然触发 `AppStore` 重入借用 Panic（`search_controller.rs:326-387`）、广场评论与投稿预检在 GPUI 执行器直调 Tokio/reqwest Panic（`launchpad_discussion.rs:502` / `launchpad_submit.rs:188`）、`ToastStore` 未被观察与 macOS/Linux 标题栏拖拽完全失效，以及 Preview 自更新端点必然 404 与 Windows Tauri 升级身份/卸载数据隔离破坏。
