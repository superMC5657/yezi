# Issue 27 · 纯领域工具下沉 `yezi-model`（URL、广场排序、分享与预排序资产）

Status: ready-for-agent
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

- [ ] `yezi-model` 保持零 IO / 零网络 / 零 DB / 零 Tokio（通过 `architecture_guards.rs` 检查），新增纯函数全部具备边界单测。
- [ ] GPUI 主页去重单测覆盖 `%` 编码与 `:443`/`:80` 端口规范化用例，与 `yezi-model::homepage` 行为一致。
- [ ] `get_app_details` 返回的 `releases[].assets` 已按推荐相关性预排序，双壳详情弹窗无需每帧重排。
- [ ] `cargo test --locked -p yezi-model --lib`、`cargo test --locked -p yezi-core --lib`、`cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri check` 全部通过。

## 边界与交付

不破坏 `AppDetail` 既有 JSON 字段向后兼容性（`wire_dto_json_contracts_stay_backward_compatible` 必须全绿）。

## Comments
