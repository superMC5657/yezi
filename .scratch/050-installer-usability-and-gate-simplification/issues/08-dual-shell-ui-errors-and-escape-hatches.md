# Issue 08: 双壳 UI 清晰反馈与用户逃生出口（Tauri + GPUI）

Status: resolved
Blocked by: 01, 02, 05, 06

## 背景与痛点

即使核心门禁放宽后，真实世界中仍会有少数需要用户做决定的场景（例如：上游确实换了打包形态、某外部安装器无法自动定位安装路径、应用属于外部便携目录不能自动删除）。目前 Tauri 和 GPUI 两个壳在这类场景下存在明显的体验断层：
1. **详情页选包兜底过于保守**：
   - `apps/tauri/src/components/AppDetailModal/index.tsx`（L220-224）与 GPUI `apps/gpui/src/modals/app_detail/install_actions.rs` 在后端未标 `recommended = true` 时直接把 `primaryAsset` 置为 `undefined`，导致主按钮变成不可点或显示“请选择文件”，用户困惑。
2. **错误文案过度技术化、缺少“逃生按钮”**：
   - 当出现安装后待核对、无官方卸载程序、或选包不兼容时，界面只展示一段红字报错（如截图中的 `⚠ 该 Release 未提供匹配当前操作系统的安装包资产`），没有就地给出清晰的下一步操作按钮（如「刷新状态」、「重新安装 / 覆盖安装」、「仅下载文件」、「打开所在目录」、「从列表移除」）。
3. **无校验资产二次确认流过重**：
   - 保持 ADR-0004 无官方 SHA-256 的明确提示，但要确保确认令牌不会因无关后台刷新频频报 `"安装请求或资产已变化，或确认已失效，请重新发起安装"`。

## 修改范围

- `crates/yezi-desktop/src/installer/approval.rs`（减少无关字段导致审批失效）
- `apps/tauri/src/components/AppDetailModal/index.tsx`
- `apps/tauri/src/components/AppDetailModal/InstallActions.tsx`
- `apps/tauri/src/app/hooks/useInstallState.ts`
- `apps/tauri/src/app/UninstallReviewDialog.tsx`
- `apps/tauri/src/views/SettingsView/sections/UninstallHistoryRow.tsx`（简化隔离/备份文案与历史清理入口）
- `apps/tauri/src/demo/tauri-mock.ts`
- `apps/gpui/src/modals/app_detail/mod.rs`
- `apps/gpui/src/modals/app_detail/install_actions.rs`
- `apps/gpui/src/shell/uninstall_review.rs`
- `apps/gpui/src/views/settings/uninstall_history.rs`（与 Tauri 对齐简化）
- `apps/gpui/src/stores/app_store/install.rs`
- `apps/gpui/src/stores/app_store/install/queue.rs`
- `assets/locales/zh-CN.json`、`assets/locales/en-US.json`

## 实施要求

1. **双壳主选包兜底对齐（Tauri + GPUI）**：
   - 优先消费核心投影的 `recommended === true` 资产；
   - 若核心未标记唯一推荐但存在当前 OS 可安装/可下载资产，按一致规则选中排首位的兼容资产作为默认候选（同时允许用户在构建产物抽屉中切换），不再轻易把主栏置空。
2. **错误提示人话化与就地逃生出口**：
   - 在不破坏现有布局与弹窗层级的前提下，针对常见受限状态提供明确、不死胡同的反馈和现有按钮引导：
     - **待核对（`InstallNeedsVerification`）**：清楚提示“安装程序已结束但暂未自动定位到应用”，提供「重新检查/刷新」与「重新安装」路径，绝不锁死按钮；
     - **外部导入/无官方卸载器/MSIX 应用**：卸载预览中清晰说明原因，并提供可用的「打开目录 / 打开系统设置」或「从列表移除」入口；
     - **仅下载资产**：直接展示「下载文件」主按钮与完成后的「打开所在文件夹」，不以红色错误呈现。
3. **稳定无校验确认体验（`approval.rs`）**：
   - `Selection` 哈希仅绑定用户真正关心的要素（`detail_id`、`version`、`asset.name`、`asset.download_url`、`asset.size_bytes`、`mode`），移除易受后台无关状态扰动的字段（如 `preview_epoch`、无关目录元数据抖动），避免用户在确认弹窗点击「继续安装」时动辄遇到“确认已失效”。
4. **对齐 Issue 06 简化双壳卸载确认与卸载历史 UI**：
   - 卸载确认窗直接说明实际操作（“移除此便携应用文件 / 调用官方卸载程序 / 仅从列表移除”），不再承诺“移入隔离区后可去卸载历史恢复或二次删除”；
   - 设置页「卸载历史」行同步精简，仅对旧版遗留的历史隔离备份保留「清理释放空间」能力，避免给新卸载制造多余状态。
5. **双端测试与本地化同步**：
   - 同步更新 `assets/locales/zh-CN.json` 与 `assets/locales/en-US.json` 及 `apps/tauri/src/demo/tauri-mock.ts`；
   - 遵守 `AGENTS.md` 的 IPC camelCase 约定与 `<CountBadge>` 规范。

## 验收标准

- [x] Tauri 与 GPUI 打开包含当前 OS 构建产物的详情页时，顶栏主操作按钮与下方资产列表状态完全一致，不再出现“下方有匹配包、顶栏报无匹配”的矛盾。
- [x] 在 `InstallNeedsVerification`、外部应用卸载、仅下载格式等状态下，双壳均有清晰可读的中英文引导和可执行下一步操作。
- [x] 无官方 SHA-256 资产弹出确认框后，后台自动刷新不会导致用户点击确认时报“确认已失效”。
- [x] 前端检查与双壳测试全绿：`pnpm check`、`pnpm build`、`pnpm build:demo`、`cargo test --locked -p yezi-tauri`、`cargo test --locked -p yezi-gpui`。

## Comments

- 主选包兜底（双壳一致）：先取核心 `recommended` 且匹配本机系统的资产；否则在核心给出的宿主顺序中取第一个 `install` 或 `update` 为 `available` 的资产；都没有时，唯一可下载的文件走下载。资产抽屉照常可切换。Tauri `AppDetailModal/index.tsx` 与 GPUI `asset_list.rs::select_primary_asset` 同一规则，两侧测试同步改为“默认选中首个可运行资产”。
- 待核对（`InstallNeedsVerification`）：文案改为“安装程序已结束，但暂未自动找到已安装的应用；可重新检查或重新安装”。Tauri 详情页新增「重新检查」（重新读取已安装列表，触发已有的待核对回执对账），GPUI 详情页同样新增；安装按钮不被锁。
- 卸载逃生出口：预览被拒或卸载失败时不再只弹红色 toast，而是保留在卸载确认窗中展示原因（预览被拒显示“YeZi 无法自动卸载此应用，应用文件保持原样”），并提供「打开所在目录」「打开系统应用设置」（仅 Windows）「从列表移除」。Tauri 新增命令 `open_installed_apps_settings`、`clear_kept_backups`（经 `yezi-core` facade），并同步 `CMD` 表与 demo mock。
- 卸载/历史文案：确认窗不再承诺“移入可恢复的隔离区”，改为直接说明删除 YeZi 安装的文件或运行官方卸载程序；单文件外部授权说明改为“只会删除下面这个文件”。设置页「卸载记录与备份」在存在旧版遗留备份时显示「清理旧备份」，完成后显示删除/失败份数（双壳）。
- 无校验确认（`approval.rs`）：`Selection` 指纹只绑定条目、版本、资产名称/地址/大小/校验值/格式、操作与目标目录；去掉安装修订号、`installation_id/generation/preview_epoch/file_proof` 与原布局，后台盘点不再让确认失效。
- 验证：`pnpm check`（186 个测试文件、1986 项通过）、`pnpm build`、`pnpm build:demo`、`cargo test -p yezi-tauri -p yezi-gpui`（GPUI 490 项、Tauri 22 项等全部通过）、clippy `-D warnings` 无告警。
