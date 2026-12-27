# 052 · 验收用例

[返回 SPEC](spec.md) · [联调工单](issues/11-integration.md)

**固定响应自动化已执行，详见[执行记录](#执行记录)。** 下列 GitHub 记录是只读核对过的样例。用固定响应模拟 GitHub，记录实际请求坐标、返回的 Release 和选中的资产。用受控测试文件验证下载和校验，无需运行真实安装程序、提交真实 Issue 或修改线上清单。

## 固定样例

| 样例 | 输入 | 必须观察到的结果 |
| --- | --- | --- |
| A01 分仓 | `id=yetone/cumora`，`release_repo=yetone/cumora-releases`。源码仓和发布仓均返回 `v0.21.1` | 源码、README、MIT 许可证和项目统计属于 `yetone/cumora`。发布页、版本、日志、资产取发布仓 Release `494102258`。应用记录始终只归原 ID |
| A02 同仓 | 使用[叶子种子清单](../../assets/data/catalog.json)中的 `rustdesk/rustdesk`，省略字段。将上游响应固定为 `1.5.5` | 详情、检查更新、选包、下载均使用 `rustdesk/rustdesk`。Windows x86_64 可选 `rustdesk-1.5.5-x86_64.exe`。无新增跨仓请求，无需改旧条目 |

A01 的[源码仓 API](https://api.github.com/repos/yetone/cumora/releases/tags/v0.21.1) 返回 Release `494103388`，上传资产为零。[发布仓 API](https://api.github.com/repos/yetone/cumora-releases/releases/tags/v0.21.1) 返回 16 个上传资产，包含下表文件及更新元数据。只对实际构建资产执行选包。A02 以 [RustDesk 的 1.5.5](https://github.com/rustdesk/rustdesk/releases/tag/1.5.5) 为基准。上述版本只用于测试，不固定产品的 latest。

| Cumora 验收环境 | 应能识别的构建资产 |
| --- | --- |
| Windows x86_64 | `Cumora-Setup-0.21.1.exe` |
| macOS arm64 | `Cumora-0.21.1-arm64.dmg` |
| Linux x86_64 | `Cumora-0.21.1.AppImage`、`cumora_0.21.1_amd64.deb`，按既有宿主能力决定可用动作 |

## 清单与投稿

| 编号 | 操作 | 通过条件 |
| --- | --- | --- |
| A03 | 两仓分别读写缺省、同仓不同大小写、跨 owner 的合法坐标，另提交空字符串、非字符串、URL、`a/..`、`a/b/c`、`a/b?x`、`a/b#tag` | 合法样例往返语义一致。清空表单省略字段。非法值在发请求前被拒绝，报错指向字段。原 ID 与清单文件路径不变 |
| A04 | 新增 A01，再对相同 ID 执行原仓重编译、换仓、撤销映射。让两个仓具有相同 tag 和不同发布日期 | 新字段按顺序进入聚合清单。同仓重编译保留动态字段，变更有效仓时不继承旧版本或日期。Stars、Forks 和收录日期不因换仓重置 |
| A05 | 分别在 Tauri、GPUI 新建草稿，填写、保存、重开、清空、重新填写。执行本地收录，分别取 Issue 预填和超长时复制的 JSON，交 Catalog 解析 | 两条投稿路径产生相同的应用载荷。分仓时保留 `release_repo`，缺省时省略。源码许可独立核验。补全版本和推导平台读取发布仓，安装标识符沿用应用名称，不能误用发布仓名称 |
| A06 | 模拟跨 owner 投稿、同 ID 更新、旧载荷缺字段，以及源码许可不通过但发布仓许可合规 | 变更来源可见且进入关联审核。旧载荷不能静默改写已审核映射。源码许可不通过时，发布仓许可不能替代。条目按源码 ID 去重 |
| A07 | 模拟 GraphQL 分批保鲜，分别让源码仓、发布仓或同批另一项出错，再模拟确认无正式版 | 成功字段独立更新。失败侧保留同来源最后有效值，不污染同批条目。明确无正式版按现有保鲜规则处理，不把错误当撤回。发布日期和版本出自同一记录 |

## 版本、失败与竞争条件

| 编号 | 操作 | 通过条件 |
| --- | --- | --- |
| A08 | 源码仓有更高 tag、完全不同的 tag 或没有 Release。发布仓提供稳定版、较新的预发行版和草稿。再使用一个有产品 tag 规则的 Catalog 样例 | 不要求同名 tag，不从源码仓取版本。按现有策略选择发布仓记录。Catalog 按应用 ID 应用原规则。只有预发行时不擅自升级通道 |
| A09 | 源码仓正常，发布仓分别超时、403、限流、仓库不可见、latest 404 且仓库可读性未知，或 GraphQL 字段失败 | 显示获取失败和重试入口，源码信息仍可用。不伪造版本、不误报无安装包或已是最新。只允许标记为过期的同来源缓存，不产生新更新通知 |
| A10 | 确认发布仓可读，无符合规则的 Release | 显示暂无可用发布版本。不可安装。不用源码仓的 tag、旧安装包或占位版本填补 |
| A11 | 发布仓有版本，分别只提供其他系统包、不兼容架构、源码包、签名、`.blockmap`、更新 YAML 或空资产。正文含有效下载链接，旧版有可用安装包 | 仍展示当前版本和具体发布页，提示当前设备无匹配包。不抓正文链接、不用自动源码归档、不退旧版。符合原规则的异平台包可仅下载。未完成资产查询时不能提前判空 |
| A12 | 同一条目分别走匿名 REST、登录手动 GraphQL、后台缓存、关注与已安装检查、本地收录保鲜。设置冻结和跳过版本 | 联网读取同一发布来源，后台沿用原联网策略。比较及通知均按源码 ID，冻结和跳过照常生效。版本确认与可安装性分开判断 |
| A13 | 旧库升级、重启、304、离线恢复，再测试同仓 → 分仓 A → 分仓 B → 同仓，含本地收录转正。让 A 的同 tag 回包晚于 B 到达 | 读回当前映射。旧 ETag、详情、更新结果、发布证据、选包和延迟回包不能影响当前结果。源码身份、已安装记录、收藏、关注和规则保留 |
| A14 | 展示后触发新发布、同 tag 重发、同名文件被替换或移除。分别执行默认安装、显式选包、仅下载、单项及批量更新 | 发布或所选资产身份变化即停止受影响项，刷新并重新确认。旧选择不会下载新文件。其他条目正常，批量结果说明跳过原因 |
| A15 | 同一资产有正确摘要、错误摘要、缺摘要，另给源码仓同名校验文件。分别测试直连和已有镜像设置 | 仅采用选定发布记录的摘要或校验清单。校验失败阻断，缺失时走原有未验证处理。镜像与校验清单的传输策略保持不变 |

## 验收记录要求

- Catalog 用脚本单测覆盖 A01–A08 的相关分支。叶子用模型、数据库、核心服务和安装引擎测试覆盖各自工单。用相同输入对照两端。
- Tauri 和 GPUI 分别验证 A01、A02、A05、A08–A15 的可观察行为，至少包含请求未完成、切换应用、失败重试和旧回包迟到。记录两端各自的结果，未执行项明确标注。
- 联调从草稿生成的 JSON 开始，经 Catalog 模拟入库、编译、保鲜、客户端同步，直到更新与下载。记录版本、发布页、实际构建资产和最终应用 ID。固定响应通过与真机验证分开记录。

## 执行记录

2026-12-27 在 Windows 使用固定 REST、GraphQL 响应、隔离数据库和回环文件服务。下表沿用上文同编号的输入与预期，记录实测结果。共享层测试覆盖双端共用的业务判断，壳层只列出实际操作过的边界。

| 编号 | 自动化结果与证据 |
| --- | --- |
| A01 | 通过。`split_release_keeps_source_identity_and_distinguishes_inaccessible_from_empty` 只查 `/repos/yetone/cumora-releases/releases/latest`，得到 [v0.21.1](https://github.com/yetone/cumora-releases/releases/tag/v0.21.1)、ID `494102258`、UTC 日期 `2026-08-01` 和该条日志。源码统计归 `yetone/cumora`，投稿许可为 MIT。选包测试识别上表四个构建文件。两端以同一份详情发起默认安装，传入的发布仓、发布节点、原始 tag、默认文件名和资产凭据完全一致。源码仓的同名 tag 不参与选包。 |
| A02 | 通过。`split_managed_update_and_rustdesk_control_keep_source_ids_after_restart` 直接读种子中的 RustDesk，访问 `/repos/rustdesk/rustdesk/releases/latest`，得到 `1.5.5` 和 `rustdesk-1.5.5-x86_64.exe`。两例以受控 ZIP 执行首次安装与更新，最终记录为 `yetone/cumora@v0.21.1` 和 `rustdesk/rustdesk@1.5.5`。联调用合成节点 `9002` 区分同仓对照。两个客户端都选择 `rustdesk-1.5.5-x86_64.exe`，安装引擎另用回环 ZIP 验证文件和记录。 |
| A03 | 通过。Catalog 的 `scripts/release-repo.test.mjs` 与叶子的 `release_repo_is_optional_but_never_silently_invalid` 验证缺省、显式同仓、跨 owner 及非法值。清空后投稿 JSON 无该字段。Tauri 注册 IPC 对空字符串、非法路径、布尔值和 null 返回 `release_repo_invalid`，回环请求为零。GPUI 编辑窗口验证同一字段。两端复制归档草稿都清除旧发布仓。 |
| A04 | 通过。Catalog 增量编译用例覆盖同 tag 换仓、撤销、保留统计和日期隔离。两端各自生成的 `apps/yetone/cumora.json` 刷新再编译，聚合结果一致。用 `reconcile_sources` 的官方直连快照路径同步，重启后从数据库恢复坐标。未写入正式清单或内置种子。 |
| A05 | 通过。`split_draft_*` 分别通过注册 IPC 和 GPUI 测试窗口保存、重开、清空、再次填写。回环服务区分分仓 `v0.21.1` 和同仓 `v1-source`。双端载荷交 Catalog 解析，`split_payload_round_trips_in_prefill_and_copy` 核对预填和复制。共享编辑器另测保留手填平台、重新推导平台和拒绝过期写入。脚本解码两端的 Issue URL，分别把正文和超过 8000 字符时复制的 JSON 交给 Catalog 的 `extractPayload`。四份解析结果一致。Tauri 用模拟剪贴板，GPUI 注入复制和打开回调。空白草稿首次读取 Linux 构建、换仓、清空、手填平台保留和不完整响应重试均有回归。 |
| A06 | 通过。Catalog 旧载荷保留审核映射，新的跨 owner 映射进入关联审核，源码许可为专有时拒绝入库。 |
| A07 | 通过。Catalog 将共享发布仓合并为一个查询。全批每项仅一侧成功时仍保存成功字段并保留失败侧的旧值。叶子由 `split_local_release_uses_independent_aliases_and_retains_last_success` 验证本地保鲜。本地保鲜按批次计划指定统计和发布的别名。富卡与两端列表分别覆盖真实 `latest`、不同日期、未知日期和离线旧响应。 |
| A08 | 通过。源码 Release 无需参与请求。Catalog 以 `bitwarden/clients` 的产品规则在 `other/builds` 跳过 CLI、草稿、预发行，选中 `desktop-v4`。同仓清空映射后使用 `v1-source`，重新指定发布仓后使用 `v0.21.1`。未按版本高低跨仓回退。 |
| A09 | 通过。分仓详情对 403、可读性未知的 404 和不完整响应返回 `unavailable`，保留项目统计。更新批次的限流和错误分支沿用既有回归。登录时无法证明公开的分仓详情按私有缓存处理，退出登录后需重新获取。`split_draft_and_empty_probe_401_only_revoke_the_sending_session` 验证当前会话与同令牌重新登录后的迟到 401。`split_private_release_survives_public_source_etag_until_logout` 验证公开源码 ETag、私有详情 TTL 命中和登出清理。超时走仓库批次测试，没有在两个桌面窗口逐项注入超时。 |
| A10 | 通过。`split_watch_retries_unknown_404_and_withdraws_only_on_readable_empty_list` 核对二次查询。确认空列表才撤回证据，详情无版本、无资产。`split_rest_withdrawal_clears_local_date_and_notifies_all_readers` 分别从详情、平台、更新入口确认撤版，核对本地库恢复手填版本、清除发版日期并广播。详情保持空发布状态。 |
| A11 | 通过。`split_empty_assets_preserve_the_real_release_without_following_body_links` 保留版本和发布页并返回 `no_match`。`split_cumora_and_rustdesk_control_rank_uploaded_builds_only` 排除源码、签名、blockmap 和 YAML。Catalog 单测覆盖 MSIX Bundle、AppX、AppX Bundle、Flatpak、Snap、手填平台的普通 ZIP 和调试符号归档。两端分别验证不可用、无正式版、无匹配包的交互状态。 |
| A12 | 通过。`split_updates_keep_the_application_key_and_release_node_across_rest_graphql_and_cache` 三次检查只发两次网络请求，目标均为同一节点。关注和本地保鲜另有分仓用例，冻结和跳过由原规则测试覆盖。受管软件检查读取候选 ID 和摘要，关注检查不查文件。GraphQL 每条 Release 请求前 100 个资产。资产页不完整或缺少身份时不能自动下载，需重新确认。缓存重算只使用检查当时存入的目标。 |
| A13 | 通过。`release_source_revision_tracks_same_tag_switches_and_restart` 验证同仓、分仓 A、分仓 B、同仓及收藏保留。另测首次新增映射时的旧平台查询、同 tag 同日旧节点、旧详情和 ETag 晚到、官方条目撤下后第三方源尝试指定发布仓。`split_v18_migration_preserves_updates_and_keeps_existing_platforms_manual` 验证 v19 迁移保留历史更新行和手填平台，空凭据不会从新详情补造。同来源离线旧资产只保留展示信息，换仓后清空。v17 无发布记录的旧详情绕过 TTL，在线重取，离线只读。`split_graduation_keeps_installation_watch_and_rule_but_invalidates_old_targets` 通过正式同步入口验证转正时清除旧更新和发布证据，保留安装、收藏、关注和跳过规则。 |
| A14 | 通过。`split_download_binds_displayed_release_and_asset_before_any_transfer` 固定展示凭据后依次替换同名资产 ID、移除资产、同 tag 重发和撤回 Release。四次操作及错误摘要均未请求文件。正确凭据读取一次 5,000,000 字节的受控文件。A02 的同仓和分仓更新使用检查更新实际返回的凭据，另测缓存凭据和无摘要确认。两端分别验证失效项跳过、批量继续。`split_default_cannot_switch_to_another_displayed_asset` 验证展示 A、B 后撤下默认 A 不会转装 B。`split_update_rejects_replacement_and_removal_from_rest_graphql_and_cache_before_transfer` 用两种联网检查和缓存凭据在共用下载入口核对 EXE、ZIP、deb、rpm 同名替换、移除、摘要改变，文件请求全部为零。同仓、分仓受控 ZIP 通过实际更新引擎验证撤换阻断和正常更新。两端分别验证旧流式事件、旧批量目标和同名选择失效。 |
| A15 | 通过。`split_checksum_uses_only_the_release_repositories_manifest` 给两仓提供内容冲突的同名校验清单，直连只读取发布仓。隔离 HTTPS 镜像用 `fixture/builds` 的地址传输并按 `fixture/tool` 命名，覆盖摘要正确、错误及缺失。清单选择和镜像传输分层测试，未请求真实镜像。Tauri 安装和仅下载均注入校验错误并验证禁止普通重试，GPUI 任务队列验证校验失败优先于迟到的取消和普通错误。回环 HTTPS 镜像测试单独运行通过。 |

### 双端与联调范围

- Tauri 通过组件、API、Demo、注册 IPC 测试。覆盖来源与发布页、显式更新失效后的选包清理、只读资产、确认后按 ID 刷新、加载期间换仓及延迟响应。自动刷新不增加浏览次数。MSIX 失败重试保留非空发布目标和原选择凭据。更新域验证换仓时按钮所依赖的列表与计数同步清零，迟到快照和事件不能恢复旧目标。
- GPUI 通过测试窗口和状态测试。覆盖草稿非法输入、保存回读和本地收录。首次加载时同步会废弃旧请求，同 tag 换仓清除旧选择。只读资产没有默认选包，批量更新跳过失效项后继续。测试窗口点击重试、关闭与切换弹窗，状态测试覆盖同名换包和迟到结果，队列验证默认及显式选包重试沿用原凭据。
- [两仓联调脚本](../../scripts/test-release-repo.mjs) 从双端草稿开始，在系统临时目录模拟入库、编译、保鲜和重编译，比较两份结果，通过生产同步入口导入同一份清单，验证重启、下载和安装更新。脚本以核心输出的 Windows x86_64 详情驱动 Tauri 组件和 GPUI 选包及队列，比较两端传回的完整发布目标。关注和平台选包另用固定样例验证。
- 未执行独立桌面逐项手测，未使用实时 GitHub Release、真实安装程序、生产投稿或上架作为验收依据。macOS 和 Linux 仅做宿主模型选包。校验、传输和错误注入主要在共享层验证，未在两套 GUI 中分别重放每一种组合。

### 复现与启用顺序

- 在 Catalog 运行 `node --test` 和 `node scripts/build-catalog.mjs --check`。131 项通过，434 条正式清单与编译结果一致。
- 在叶子运行 `node scripts/test-release-repo.mjs <本地 yezi-catalog 目录>`、`pnpm check`、`pnpm build`、`cargo fmt --all -- --check` 和以下 Rust 回归。Vitest 并发上限为 6，192 个文件共 2382 项通过，1 项依赖临时载荷的测试在联调脚本中单独通过。另用独立临时输出目录执行 `pnpm build:demo`。Rust 回归通过 2561 项，失败 0 项，默认忽略 16 项。其中 GPUI 双端目标对照由联调脚本执行，HTTPS 镜像测试通过 `python scripts/test-offline-https-manual-archive.py` 单独执行，两项均通过。其余 14 项依赖专用桌面、真实应用、工具链或性能环境，未执行。

```sh
cargo test --locked --workspace --no-fail-fast --message-format short
```

旧客户端忽略 `release_repo`，可能继续查询源码仓并找不到安装包。先部署两仓契约并发布支持该字段的客户端，再按正常审核流程启用分仓条目和同步种子。Launchpad、官网广场投稿、客户端自更新及其他托管源不参与此流程。
