# Issue 27 · 纯领域工具下沉 `yezi-model`（URL、广场排序、分享与预排序资产）

Status: resolved
Blocked by: 05, 23, 24

[S08 · 共享资源、领域规则与长列表](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [05](../../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[23](../../07-shared-capabilities/issues/23-tauri-backup-drafts-and-preferences.md)（S07）、[24](../../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）。直接后续为 [28](28-dual-shell-virtualization-and-modal-caching.md)。

## 目标与复现输入

双壳之间存在大量手写重复的纯领域计算逻辑，且已出现细微漂移：
1. 主页 URL 规范化与同仓去重：`crates/yezi-model/src/homepage.rs:24-148` 已实现规范版，但 GPUI `utils/app_helper.rs:312-404` 自己手写解析且漏了 `%` 解码与 `:443`/`:80` 端口归一化，Tauri `utils/appHelper.ts:403-470` 也维护了第 3 份。
2. Release 资产过滤、相关性打分与排序：后端已有 `score_asset_for_repo_and_host`，Tauri `appHelper.ts:155-358` 与 GPUI `app_helper.rs:65-292` 又各自维护 20 条后缀 + 14 条短语表并在每次详情渲染重算。
3. 广场 3 模式排序与热度公式（`sortLaunchpad.ts` vs `launchpad/sort.rs`，GPUI 还自写了 `parse_iso_timestamp_ms`）、分享徽章/合集 Markdown（`shareBadge.ts`/`collectionShare.ts` vs `share_badge.rs`/`collection_share.rs`）、已安装筛选与统计（`manageModel.ts` vs `manage_model.rs`，且 GPUI 存在两份 KB 精度不同的 `format_bytes`）。

## 生产入口

- `crates/yezi-model/src/{homepage.rs,launchpad_models.rs,catalog_models.rs,models.rs}`
- `crates/yezi-catalog/src/repositories/detail_service.rs`、`crates/yezi-core/src/lib.rs`
- `apps/gpui/src/{utils/app_helper.rs,utils/share_badge.rs,utils/collection_share.rs,views/launchpad/sort.rs,views/installed/manage_model.rs}`
- `apps/tauri/src/{utils/appHelper.ts,utils/shareBadge.ts,utils/collectionShare.ts,views/LaunchpadView/sortLaunchpad.ts,views/manage/manageModel.ts}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **GPUI 复用 `yezi-model`（经 `yezi-core` 重导出）**：
   - 删除 GPUI 手写主页解析器，直接调用 `yezi_core::models::homepage::{normalize_http_homepage, is_same_repo_homepage}`；
   - 统一 GPUI 重复的 `format_bytes` 精度实现。
2. **新增 `yezi-model` 纯函数**：
   - 广场排序与热度打分 `sort_launchpad_entries`；
   - 分享徽章与合集 Markdown 生成 `build_share_badge_artifacts` / `build_collection_markdown`；
   - 已安装应用的 `infer_installed_fallback_platforms`、`select_updatable_installed`、`compute_installed_stats` 及 `INSTALL_METHOD_LABELS`。
   - GPUI 直接调用上述纯函数，Tauri 通过轻量薄适配或共享黄金样例 parity 测试锁定一致行为（需服务端计算的如详情资产排序由后端直接返回）。
3. **预排序 Release 资产**：在 `detail_service.rs` 构造 `AppDetail` 时即按宿主平台与相关性打分预排各 Release 资产顺序（或在返回结构中附带推荐排序），消除 Tauri 与 GPUI 在弹窗渲染期重复打分排序。

## 实施验收清单

- [x] `yezi-model` 保持零 IO / 零网络 / 零 DB / 零 Tokio（通过 `architecture_guards.rs` 检查），新增纯函数全部具备边界单测。
- [x] GPUI 主页去重单测覆盖 `%` 编码与 `:443`/`:80` 端口规范化用例，与 `yezi-model::homepage` 行为一致。
- [x] `get_app_details` 返回的 `releases[]`（实际扁平 DTO）已按推荐相关性预排序，双壳详情弹窗无需每帧重排。
- [x] `cargo test --locked -p yezi-model --lib`、`cargo test --locked -p yezi-core --lib`、`cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri check` 全部通过。

## 边界与交付

不破坏 `AppDetail` 既有 JSON 字段向后兼容性（`wire_dto_json_contracts_stay_backward_compatible` 必须全绿）。

## Comments

### 生产口径与证据

- 基线为 `30285a8028b41a62e50a69d88fe42f0ae59413f8`（23/24 已签），候选仅另叠已签双语 `88b2fbd827a4898056e63d53d90bd9ee00872b13`，纯代码/测试树 `812b35bb4573d4da5262a40fd23a83d884a45f41`。基线只叠对应测试/计数探针，不改生产逻辑。
- 真实 IPC 的详情是扁平 `releases: ReleaseAsset[]`。在 Core 公开门面完成本机宿主、能力和已观察包选择的投影之后统一对数组排序，故所有 fresh、304、旧 TTL 缓存路径都遵循同一交付顺序。现有缓存格式、鉴权、安装下载与手动选包决策不变。两壳有完整本地 `actions` 时不再评分/排序，仍按显式名称选择及 Core 推荐；缺失投影的旧夹具和 Demo 保留本地回退排序入口。
- 真实 GPUI 模态用同一探针绘制 6 次：原树 `12` 次评分排序（预期红，exit 101），候选 `0` 次（exit 0）；同时锁定服务顺序和手动选包。这里量的是排序调用次数，不是整帧时间。Tauri 原生产模态的 64 行基线本已 memo 化：挂载 1 次、同引用 6 次重绘 0 次、等值新数组及换数据各 1 次；原树实际 Drawer 负控确实把服务给出的两行反排（exit 1）。候选生产模态内有能力的列表挂载、6 次重绘和新 DTO 合计 0 次，按给定顺序显示、显式名称在换序后不丢，并用无能力 DTO 证明回退仍执行 1 次。
- 真实 SQLite 旧顺序→Core 门面与 Tauri `MockRuntime` 的 `get_app_details` 夹具共享一套输入；x86-64 Linux 顺序 AppImage、DEB、tar.gz、异平台 ZIP，经过真实 TTL 快径，保留原有扁平结构、超 JS 安全精度的十进制字符串 ID、URL、SHA-256、推荐和本机动作；不联系公网。另有 19 个 URL、14 个时间戳、7 个广场条目三档顺序、已装筛选/统计与格式、2 个徽章和合集 Markdown 的同源 Rust/TS 黄金样例；GPUI 私有断言具体覆盖 `%xx`、`:443`、`:80` 与非默认端口。

- 云端 Linux 冻结源码验收：Model 53 通过；Core 库 223 通过（Cargo 构建的同一 ELF 在 crate cwd、独立可写 HOME 重放） / 11 仓库既有忽略，新增 Core 详情集成 1/1；架构 24/24（含零 I/O 与既有 wire 兼容）；Assets/Catalog 分别 24/24、463/463；GPUI 485 通过 / 3 仓库既有忽略，另仅过滤用户指定的 3 个云端 socket 测试；Tauri Rust 30/30（含真实 Mock IPC 和隔离私有 dpkg 包数据库）。`pnpm --dir apps/tauri check --maxWorkers=1` 通过（184 文件、1971/1971），正式与 Demo 构建通过；`cargo fmt --all -- --check`、严格全工作区全目标 Clippy `-D warnings` 均通过。未运行 Windows/macOS 原生桌面或真实 Tauri WebView。
- 实现与关联验证提交：`b1269d84`。
