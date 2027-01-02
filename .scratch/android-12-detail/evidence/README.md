# Android 12 · 完整详情、README 与构建资产开发验证

2027-01-02，Windows x64，`dev-android`，开发前基线 `23bbd4fb`，产品 `6fa815a7`。范围为 12-01 至 12-03。本页的测试、设备和截图记录属于开发期产品，最终产品 `f471c2a7` 的结果见[评审与复验](review/README.md)。下面的实现说明与最终产品一致。

[元数据](../issues/01-metadata.md) · [README](../issues/02-readme.md) · [文件](../issues/03-files.md) · [测试](tests.md) · [设备](device.md) · [界面截图](visual.md)

## 提交

| 提交 | 内容 |
| --- | --- |
| `23b8fa61` | README 读取失败的原因，任一发布文件与同版校验清单的核对 |
| `bad4286b` | 核心提供 README 页、发布文件清单、文件导出和最近浏览清空，GPUI 改用核心的清空规则 |
| `e2687220` | 移动命令、Kotlin 导出与系统交付，能力快照增加 `export_files`、`open_links`、`clipboard` |
| `cf0e8d54` `334ab436` | README 渲染、图片回填和正文准备由 Tauri 与移动壳共用 |
| `0ba806e3` `f1f575d4` | 移动详情页、README、图片预览、构建文件、相似项目、继续查看和测试 |
| `28907cb4` | 写出文件时按钮写明取消保存 |
| `8b0f0ab5` | 发布仓已转移时说明新坐标，不再提示刷新 |
| `c1e414f9` | 没有其他图标可换时给出说明 |
| `6fa815a7` | 浏览版不再把文件标为可安装 |

## 桌面入口与共享路径

| 桌面命令 | 共享实现 | 移动命令 |
| --- | --- | --- |
| `get_app_details` | [browse](../../../crates/yezi-core/src/services/catalog_detail/browse.rs) 的详情增加项目资料和发布文件 | `browse_detail` |
| `get_similar_apps` | 同一相似推荐服务，含理由 | `similar_apps` |
| `get_confirmed_icons_batch`、`get_cached_app_details_batch` | 已确认图标，移动端每批至多 48 项 | `confirmed_icons` |
| `cycle_app_icon`、`restore_or_fetch_icon_cycle`、`get_or_fetch_icon` | 图标门面 | `icon_source`、`catalog_icon` |
| `record_app_view`、`get_recently_viewed_apps` | [history](../../../crates/yezi-core/src/services/history.rs)，清空规则由 GPUI 提到核心 | `recent_views`，一次编辑并返回整份列表 |
| `get_readme_variants` | [readme](../../../crates/yezi-core/src/services/catalog_detail/browse/readme.rs) 先给本地正文，再说明更新失败的原因 | `readme_page` |
| `prepare_readme` | 正文准备在核心，净化和图片回填在 [readmeRender](../../../apps/tauri/src/components/AppDetailModal/readmeRender.ts) 与 [markdownImages](../../../apps/tauri/src/services/markdownImages.ts) | `prepare_readme` |
| `fetch_or_cache_asset_url` | 资产缓存，不带访问令牌 | `readme_image`，返回 `data:` 图片 |
| `open_url` | 外链校验 `validate_external_http_url` 在 yezi-model | `hand_off` |
| `cached_card_actions`、`download_asset` | [files](../../../crates/yezi-core/src/services/catalog_detail/browse/files.rs) 与 [file_export](../../../crates/yezi-core/src/services/file_export.rs)，复用 05 的传输 | `file_exports`、`start_file_export`、`save_file_export`、`stop_saving_export`、`cancel_file_export` |

导出与安装使用各自的命令、键和私有目录，导出写入用户选择的文档，安装使用系统安装会话。导出键不能选中 APK，APK 选择键也不能开始导出。

## 与规格的差别

1. **README 在页面末尾。** 首屏是身份、版本和主操作，其后是文件、项目信息和相似项目。README 很长，放在中间会让相似项目难以到达。
2. **最近浏览不按平台筛选。** 首页精选按运行平台筛选，「继续查看」列出用户看过的全部项目。清空规则原在 GPUI，现由核心提供，两端共用，再次打开的项目会重新出现。Tauri 有一份等价实现，由共享样例锁定。
3. **动态徽章不进永久缓存。** 与桌面相同，离线时显示替代文字和重试，恢复联网后自动补齐。
4. **取消后从头下载。** 导出任务只属于本次运行，重启后私有目录清空。断点与后台队列属于 18。
5. **发布仓已转移的项目不能在应用内下载。** 收录坐标与文件地址不一致时，05 起的同仓校验会拒绝全部文件。核心给出 `moved_to`，界面说明新坐标并保留发布页链接。放宽校验要同时修改安装选择的身份规则，不在本步处理。实例是 FlClash，收录为 `chen08209/flclash`，文件属于 `concord-net/FlClash`，需要更新清单。

## 衔接点

- **13** 开发者一行只打开托管源主页。作者页和关注从「项目信息」的开发者一行接入。README 之外没有账号动作的占位按钮。
- **18** 后台下载、断点和存储管理接入 `file_export` 与 `apk_download` 的任务快照。
- **19** 分享从详情操作区接入，可沿用 `hand_off` 的能力核对。11-01 第四条中的分享仍待 19 复验。
- **15** 「收录状态」一行保持不变。

## 剩余限制

- 没有 ARM64 真机、API 24 设备和 iOS 设备。iOS 场景为宿主模拟。没有使用 GitHub 账号。
- 写出时空间不足没有在设备上复现。测试用提供者指向 `/dev/full`，被 SELinux 拒绝，走的是「无法写入」。
- 匿名 GitHub 配额每小时 60 次。用尽时详情和 README 都写明请求过于频繁，可以重试。
