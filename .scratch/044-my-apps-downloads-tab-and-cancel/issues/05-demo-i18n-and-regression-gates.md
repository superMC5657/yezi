# Issue 05: Demo Mock、国际化文案与全量门禁回归验证

Status: resolved
Blocked by: 03, 04

## Summary

补齐 Demo 模式下的 `cancel_download` 模拟处理、中英文国际化文案，并执行全仓前后端类型检查、单测与契约门禁回归验证。

## Scope

- Allowed to modify:
  - `src/demo/tauri-mock.ts`
  - `src/demo/handlers/installer.ts`
  - `src/demo/handlers/statefulHandlers.test.ts`（或相关 Demo 单测）
  - `src/locales/zh-CN.json`
  - `src/locales/en-US.json`
- Do not modify:
  - `src-tauri/*`（仅运行只读测试命令）

## Implementation Details

1. **Demo Mock 补齐（`src/demo/handlers/installer.ts` & `src/demo/tauri-mock.ts`）**
   - 在 `src/demo/tauri-mock.ts` 注册 `case 'cancel_download':` 分发到 `handleCancelDownload(a)`。
   - 在 `src/demo/handlers/installer.ts`：
     - 维护内存取消集合 `cancelledDemoDownloads: Set<string>`；
     - `handleInstallApp`（以及可选异步版 `handleDownloadAsset`）在循环发射 `yezi://download-progress` 期间检查是否被取消：若命中取消标记，发射 `state: 'cancelled'` 事件并抛出 `Error('download-cancelled: 下载已取消')`；在正常下载循环结束后发射一次 `state: 'installing'`，随后再落盘 `installed`；
     - 新增 `handleCancelDownload(a: InvokeArgs): boolean`，仅用 `argStr(a, 'appId')` 读取 camelCase 参数（严禁 snake_case 回退，满足 `ipcArgsNaming.test.ts`）。

2. **国际化文案（`src/locales/zh-CN.json` & `src/locales/en-US.json`）**
   - `installed.*` 新增：
     - `filter_downloads`: `"下载"` / `"Downloads"`
     - `downloads_empty_title` / `downloads_empty_desc`
     - `downloads_clear_finished`: `"清空已结束"` / `"Clear Finished"`
     - `download_mode_install` / `download_mode_update` / `download_mode_only`
     - `download_status_installing` / `download_status_completed` / `download_status_cancelled` / `download_status_cancelling`
     - `cancel_download` / `retry_download` / `remove_download_record` / `open_folder`
   - `detail.install.*` 新增：
     - `cancel_download`: `"取消下载"` / `"Cancel Download"`
     - `cancelling_download`: `"正在取消..."` / `"Cancelling..."`
     - `cancel_download_title`
     - `download_cancelled`: `"已取消下载"` / `"Download cancelled"`
   - `toast.*` 按需补充取消下载温和提示键（严禁任何带括号计数如 `下载 ({{count}})`，确保通过 `countDisplay.test.ts`）。

3. **全量门禁回归**
   - 运行 Rust 测试与 Clippy：`cargo test --manifest-path src-tauri/Cargo.toml`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`；
   - 运行前端全套测试与构建检查：`npx tsc --noEmit`、`pnpm test`（含 `countDisplay.test.ts`、`ipcArgsNaming.test.ts`、`noDirectInvoke.test.ts`、`i18n.test.ts`）、`pnpm build`（及 Demo 构建验证）。

## Acceptance Criteria

- [ ] `src/demo/tauri-mock.ts` 支持 `cancel_download`，且 `ipcArgsNaming.test.ts` 与 `noDirectInvoke.test.ts` 通过；
- [ ] `zh-CN.json` 与 `en-US.json` 键完全对齐，`i18n.test.ts` 与 `countDisplay.test.ts` 通过；
- [ ] `cargo test`、`cargo clippy`、`npx tsc --noEmit`、`pnpm test`、`pnpm build` 全量通过。
