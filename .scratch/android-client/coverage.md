# Android 与桌面功能对照

[总规格](spec.md) · [最终核对工单](../android-22-parity/issues/01-audit.md) · 基线 `4ac2b541` · **01–12（含 09A）已实施并评审，完整对照待 22 验收**

[09A 复验](../android-09a-platform/evidence/review/README.md) · [10 复验和集成结果](../android-10-account/evidence/review/README.md) · [11 评审和复验](../android-11-discovery/evidence/review/README.md) · [12 评审和复验](../android-12-detail/evidence/review/README.md) · [下一步 13](../android-13-library/spec.md) · [08 正式发布仍受阻](../android-08-release/evidence/decision.md)

产品 `23c6bc98` 的 152 个桌面 Tauri 命令在下列命令表各出现一次。10 的账号入口、设备码、身份读取和退出已接通。授权服务和两组账号使用本地回放。详情可登录并返回，Star、关注、画像和广场评论仅验证消费者替身，真实页面与写入留给对应工单。两个 Android 渠道和宿主模拟 iOS 的结果分列于[测试与设备记录](../android-10-account/evidence/review/README.md)。

11 接通了分类、最新、在线搜索、历史和六个趋势榜，对应的 15 个桌面命令由七个移动命令承接，见[命令对照](../android-11-discovery/evidence/README.md#桌面入口与共享路径)。两轮评审已完成，最终产品 `a9b7d5af` 的两个渠道在模拟器上联网和离线[复验](../android-11-discovery/evidence/review/README.md)，iOS 为宿主模拟。列表中的「移入收录」待 15 接入，分享待 19。

12 接通了完整详情、README 和发布文件导出，对应的 15 个桌面命令见[命令对照](../android-12-detail/evidence/README.md#桌面入口与共享路径)。两轮评审已完成，最终产品 `f471c2a7` 的两个渠道在模拟器上[复验](../android-12-detail/evidence/review/device.md)，iOS 为宿主模拟。只读取 GitHub 的 README，其他托管源给出源码仓链接。开发者主页和关注待 13 接入，后台下载队列待 18。

[09A](../android-09a-platform/spec.md) 依据 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md) 横向复验 01–09，不新增桌面命令。10–22 每项分别记录共享业务结果、Android 专属操作和无该能力时的行为。模拟 iOS、Apple 目标构建、模拟器和真机各列证据，不能互相替代。

## 移动界面证据

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端) 复核。01–09 保留原验收记录，新增验证写入对应的 09A 工单。10–21 在各自工单 Comments 关联证据，22 从工单汇总，不重复复制截图。

| 范围 | 复核重点 | 记录位置 |
| --- | --- | --- |
| 01–02 | 通用会话、系统返回、安全区和权限拒绝 | [09A-01](../android-09a-platform/issues/01-capabilities.md) |
| 03–07 | 首页到详情、下载、安装确认与更新 | [09A-02](../android-09a-platform/issues/02-browse.md) |
| 08–09 | 构建身份、设置分组、外观和文档授权 | [09A-03](../android-09a-platform/issues/03-regression.md) |
| 10–16 | 账号、发现、阅读、收藏、推荐、编辑和广场 | 各工单的移动界面验收 |
| 17–21 | 受限系统操作、任务恢复、分享、数据和自更新 | 各工单的移动界面验收 |
| 22 | 按设备与构建复查遗漏和关键失败 | [核对](../android-22-parity/issues/01-audit.md) · [旅程](../android-22-parity/issues/02-journeys.md) · [候选](../android-22-parity/issues/03-candidate.md) |

有界面变化时记录提交、设备或替身、渠道、语言、主题、字号、操作步骤和实际结果。覆盖浅色、深色及窄屏大字号，选取正常与本工单最易受影响的失败或受限状态，涉及输入时检查软键盘。使用固定数据和脱敏截图，避免暴露凭据、设备码和私人内容。时序与权限用测试或调用记录证明。纯核心检查使用测试结果。缺失环境标明受阻或未执行。

## 如何使用

从 [Tauri 注册表](../../apps/tauri/src-tauri/src/lib.rs) 的整个 `generate_handler!` 列表对照 [Tauri 页面](../../apps/tauri/src/views)、[GPUI 页面](../../apps/gpui/src/views)、[GPUI 弹窗](../../apps/gpui/src/modals) 与[共享门面](../../crates/yezi-core/src/services/facades.rs)。基线共 152 个命令，含 [commands](../../apps/tauri/src-tauri/src/commands.rs) 的 150 个和 [z_log](../../apps/tauri/src-tauri/src/z_log.rs) 的 2 个。134 个安排共享行为或 Android 对应操作，18 个属于插件或桌面专有实现。每个命令在下面两张命令表中只列一次。01–08 已有的基础链路由后续工单扩展并复验。

对照按用户要完成的事判断。不能据此把桌面命令整批注册到手机。仅界面操作、事件订阅和 GPUI 直接调用核心的功能另按用户路径验收。每项执行时在对应工单的 Comments 记录桌面基线、移动结果、模拟数据或设备、失败和差异。

## 没有一一对应命令的入口

| 桌面入口或场景 | Android 目标和验收依据 |
| --- | --- |
| 侧栏、搜索框、页面滚动、弹窗、键盘操作 | [03 导航](../android-03-catalog/issues/02-navigation.md)、[11 全局筛选](../android-11-discovery/issues/01-platform.md)、[22 设备回归](../android-22-parity/issues/02-journeys.md) 验证系统返回、读屏、键盘遮挡和状态恢复 |
| 确认提示、错误提示、离线状态、角标与刷新 | [02 启动](../android-02-shell/spec.md) 和 [22 跨页测试](../android-22-parity/spec.md) 验证用户取消、重试、延迟结果、未读计数与滞后恢复 |
| 设置六组、账号入口、偏好和外观 | [09 设置](../android-09-settings/spec.md)、[10 账号](../android-10-account/spec.md)、[14 画像](../android-14-recommend/spec.md)、[17 更新](../android-17-management/spec.md)、[18 存储](../android-18-background/spec.md)、[20 数据](../android-20-data/spec.md)、[21 自更新](../android-21-client-update/spec.md) |
| 详情页图标级别、语言、徽标、复制、开发者与外链 | [12 详情](../android-12-detail/spec.md)、[13 作者](../android-13-library/issues/04-profile.md)、[19 徽章](../android-19-share/issues/03-badge.md) |
| README 图片预览与作者仓库视图 | [12 图片](../android-12-detail/issues/02-readme.md) 核对切换、缩放与复制。[13 作者](../android-13-library/issues/04-profile.md) 核对分类、排序和 Fork 筛选 |
| 公开 Star 查询、批量收藏与合集分享 | [13 Star](../android-13-library/issues/03-star.md) 核对匿名、本人、指定用户及已加载项目的筛选。[19 合集](../android-19-share/issues/02-collection.md) 核对全部收藏和 Markdown 回退 |
| 收录编辑器、本地标记与提交对话框 | [15 收录](../android-15-catalog-editor/spec.md) 对照两个编辑器的字段、冲突、四组计数、提交状态和归档保护 |
| 广场置顶、排序、讨论草稿和投稿入口 | [16 广场](../android-16-launchpad/spec.md) 对照匿名、登录、换帖、换号、群邀请和网页回退 |
| 更新日志、批量预览、逐项确认、已完成下载和系统通知 | [17 我的应用](../android-17-management/spec.md) 与 [18 后台](../android-18-background/spec.md) 核对安装会话、任务恢复、仅清记录和本地提醒的联网边界 |
| 两壳的诊断日志、桌面文件选择与路径复制 | [20 诊断](../android-20-data/issues/03-diagnostics.md) 与 [18 导出](../android-18-background/issues/01-storage.md) 使用系统文档授权和分享。[17 应用信息](../android-17-management/issues/01-inventory.md) 提供复制实际包名 |
| 协议唤起与单实例转发 | [19 深链](../android-19-share/issues/01-routes.md) 由 Android 冷启动或热启动接收 Intent，业务解析共用核心 |
| 应用内更新与客户端重启 | [21 自更新](../android-21-client-update/spec.md) 由渠道或系统处理安装，重开后核对实际版本 |

## 对齐或采用系统等效操作

| 主要验收工单 | Tauri 参照命令 |
| --- | --- |
| [02-02 启动与事件](../android-02-shell/issues/02-bootstrap.md) | `get_startup_snapshot` |
| [06-02 系统安装](../android-06-install/issues/02-session.md) | `install_app` |
| [09-01 外观、语言与偏好持久化](../android-09-settings/issues/01-appearance.md) | `get_runtime_config`、`get_settings`、`ui_prefs_get`、`ui_prefs_set`、`save_setting` |
| [09-02 镜像、代理、测速与配额](../android-09-settings/issues/02-network.md) | `switch_mirror`、`list_host_quotas`、`test_proxy` |
| [09-03 清单源编辑、同步与详情缓存](../android-09-settings/issues/03-sources.md) | `get_startup_catalog_sync_token`、`acknowledge_startup_catalog_sync`、`sync_catalog`、`consume_startup_catalog_synced` |
| [10-01 设备码登录与浏览器返回](../android-10-account/issues/01-device.md) | `oauth_device_start`、`oauth_device_poll` |
| [10-02 账号快照、凭据保护与失效](../android-10-account/issues/02-session.md) | `get_oauth_user`、`oauth_logout` |
| [10-03 统一登录提示与账号切换](../android-10-account/issues/03-actions.md) | 见工单中的交互与验收场景 |
| [11-01 平台面板、分类与最新](../android-11-discovery/issues/01-platform.md) | `get_category_apps`、`get_latest_catalog_apps`、`get_platforms_lite`、`get_platforms_lite_batch` |
| [11-02 多源搜索、平替与历史](../android-11-discovery/issues/02-search.md) | `search_apps`、`search_apps_online`、`get_search_list_cache`、`save_search_list_cache`、`record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query` |
| [11-03 趋势六榜与仓库富卡](../android-11-discovery/issues/03-trends.md) | `enrich_trend_repos`、`get_trend_board`、`get_repo_cards_batch` |
| [12-01 详情元数据、图标和相似推荐](../android-12-detail/issues/01-metadata.md) | `get_app_details`、`get_similar_apps`、`get_cached_app_details_batch`、`get_confirmed_icons_batch`、`record_app_view`、`get_recently_viewed_apps`、`get_or_fetch_icon`、`cycle_app_icon`、`restore_or_fetch_icon_cycle` |
| [12-02 README 多语言和资源渲染](../android-12-detail/issues/02-readme.md) | `prepare_readme`、`get_readme_variants`、`fetch_or_cache_asset_url`、`open_url` |
| [12-03 版本、资产与仅下载](../android-12-detail/issues/03-files.md) | `cached_card_actions`、`download_asset` |
| [13-01 三个来源与未收录条目](../android-13-library/issues/01-tabs.md) | `get_favorites`、`get_favorite_entries`、`add_favorite`、`toggle_favorite`、`watch_app`、`unwatch_app`、`get_watched_apps` |
| [13-02 发版提醒与已忽略列表](../android-13-library/issues/02-watch.md) | `get_watch_notifications`、`check_watched_updates`、`dismiss_watch_notification`、`get_dismissed_watch_notifications`、`restore_watch_notification` |
| [13-03 GitHub Star 列表与仓库操作](../android-13-library/issues/03-star.md) | `list_github_starred`、`get_starred_feed_cache`、`save_starred_feed_cache`、`repository_star`、`star_app`、`unstar_app`、`fetch_starred_status` |
| [13-04 开发者主页和关注作者](../android-13-library/issues/04-profile.md) | `get_developer_profile`、`check_github_following`、`follow_github_user`、`unfollow_github_user` |
| [14-01 兴趣种子与推荐货架](../android-14-recommend/issues/01-shelves.md) | `get_featured_page`、`save_interest_seeds` |
| [14-02 信号同步与画像看板](../android-14-recommend/issues/02-privacy.md) | `get_affinity_profile_summary`、`sync_affinity_signals` |
| [14-03 减少推荐与清空反馈](../android-14-recommend/issues/03-feedback.md) | `dismiss_featured`、`clear_feed_feedback` |
| [15-01 草稿入口与仓库预填](../android-15-catalog-editor/issues/01-draft.md) | `list_custom_apps`、`move_in_to_draft`、`draft_from_repo`、`save_custom_app`、`delete_custom_app` |
| [15-02 完整字段、发布仓与许可校验](../android-15-catalog-editor/issues/02-validation.md) | `get_license_allowlist`、`validate_custom_draft` |
| [15-03 收录、本地回退与转正](../android-15-catalog-editor/issues/03-overlay.md) | `collect_local_app`、`revert_collected_to_draft` |
| [15-04 预填官方 Issue 与登记提交](../android-15-catalog-editor/issues/04-issue.md) | `withdraw_submitted`、`mark_submitted`、`get_custom_app_pr_url`、`get_custom_app_pr_payload` |
| [16-01 置顶、作品流和讨论热度](../android-16-launchpad/issues/01-feed.md) | `get_launchpad_feed`、`sync_launchpad_discussions` |
| [16-02 阅读讨论和作者跳转](../android-16-launchpad/issues/02-read.md) | `get_launchpad_discussion` |
| [16-03 评论、回复、顶帖与表情](../android-16-launchpad/issues/03-write.md) | `add_launchpad_comment`、`toggle_launchpad_upvote`、`toggle_launchpad_comment_upvote`、`toggle_launchpad_reaction` |
| [16-04 邀请校验、投稿预检与网页提交](../android-16-launchpad/issues/04-submit.md) | `build_launchpad_issue_url`、`validate_launchpad_invites`、`preflight_launchpad_submission` |
| [17-01 可见应用匹配、版本与失效关联](../android-17-management/issues/01-inventory.md) | `get_installed_apps`、`unmanage_app`、`scan_and_match_local_apps`、`list_unavailable_links`、`forget_unavailable_link`、`import_matched_apps`、`launch_app`、`probe_app_version`、`set_app_version`、`open_installed_apps_settings` |
| [17-02 更新规则与管理视图](../android-17-management/issues/02-rules.md) | `get_update_rules`、`set_app_skip_version`、`set_app_frozen`、`set_app_hidden` |
| [17-03 流式检查与全部更新](../android-17-management/issues/03-batch.md) | `check_for_updates`、`get_cached_updates` |
| [17-04 卸载记录与受控文件清理](../android-17-management/issues/04-history.md) | `uninstall_app`、`uninstall_history_page` |
| [18-01 下载列表、导出目标与文件访问](../android-18-background/issues/01-storage.md) | `download_progress_snapshot`、`cancel_download`、`select_folder`、`show_file_in_folder` |
| [18-02 后台传输与任务恢复](../android-18-background/issues/02-transfer.md) | 见工单中的交互与验收场景 |
| [18-03 检查频率与通知操作](../android-18-background/issues/03-schedule.md) | 见工单中的交互与验收场景 |
| [19-01 统一处理深链与导航恢复](../android-19-share/issues/01-routes.md) | `handle_deep_link`、`get_cli_deep_link` |
| [19-02 合集生成、解析与勾选安装](../android-19-share/issues/02-collection.md) | `build_collection_deeplink`、`resolve_collection_apps` |
| [19-03 单项目徽章、复制和系统分享](../android-19-share/issues/03-badge.md) | 见工单中的交互与验收场景 |
| [20-01 版本化备份导出](../android-20-data/issues/01-export.md) | `export_backup_to` |
| [20-02 预检、合并与失败恢复](../android-20-data/issues/02-import.md) | `import_user_data` |
| [20-03 日志导出与数据说明](../android-20-data/issues/03-diagnostics.md) | `zlog_get_dir`、`zlog_export_bundle` |
| [21-01 客户端版本与更新来源](../android-21-client-update/issues/01-offer.md) | `client_update_check` |
| [21-02 下载、取消与系统授权升级](../android-21-client-update/issues/02-install.md) | `client_update_download`、`client_update_cancel` |
| [21-03 跨进程升级结果与数据保留](../android-21-client-update/issues/03-recover.md) | `client_update_restart` |
| [22-01 核对命令、页面与设置覆盖](../android-22-parity/issues/01-audit.md) | 见工单中的交互与验收场景 |
| [22-02 跨功能场景与设备回归](../android-22-parity/issues/02-journeys.md) | 见工单中的交互与验收场景 |
| [22-03 构建完整候选与记录发布结论](../android-22-parity/issues/03-candidate.md) | 见工单中的交互与验收场景 |

## 只排除插件和桌面专有能力

| 排除范围 | 对应命令 |
| --- | --- |
| 叶子插件、市场、SDK、Bun 和 README 扩展操作 | `plugin_action`、`plugin_reference`、`plugin_preview` |
| 桌面任意目录、便携布局、文件接管和自定义扫描路径 | `open_folder`、`preview_file_consent`、`preview_install_dir`、`list_custom_scan_dirs`、`save_custom_scan_dirs` |
| 桌面卸载残留重扫、目录定位与保留备份管理 | `clean_leftovers`、`open_leftover_directory`、`rescan_leftovers`、`has_kept_backups`、`clear_kept_backups` |
| [桌面文件接管、备份恢复及 PATH 变更](../../crates/yezi-desktop/src/installer/actions.rs)的预览、执行和[撤销确认](../../crates/yezi-core/src/services/installer_uninstall.rs) | `preview_action`、`apply_action`、`revoke_review` |
| 桌面终端和本地命令行工具选项 | `tool_options`、`launch_terminal` |

桌面窗口材质、标题栏缩放和几何记忆、开机自启、桌面快捷方式、注册表、终端、系统包管理器及 Node 全局包、桌面文件替换与安装目录接管不移植。Android 使用系统安装会话、用户可见包关联和受控文件导出。应用管理、版本调整、卸载历史、下载、分享及客户端更新仍需按表验收。

## 验收记录要求

每轮以被测提交重新核查注册表和 GPUI 用户入口。出现新功能、平台受限或两壳行为冲突时分别补入对应工单，标注证据和处理结果。对齐、系统等效、插件排除、桌面排除、尚未完成分开记录。丢失用户可执行的业务操作时不能仅以 Android 交互不同为由标记通过。
