# Issue 26 · 合并单源 `assets/locales/`、清理 45 死键与真校验 `tokens.css`

Status: ready-for-agent
Blocked by: 05, 18, 21, 23

[S08 · 共享资源、领域规则与长列表](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [05](../../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[18](../../05-tauri-render/issues/18-tauri-code-splitting-and-css-perf.md)（S05）、[21](../../06-gpui-render/issues/21-gpui-offscreen-guards-resize-and-i18n.md)（S06）、[23](../../07-shared-capabilities/issues/23-tauri-backup-drafts-and-preferences.md)（S07）。没有直接后续。

## 目标与复现输入

1. `apps/tauri/src/locales/{en-US,zh-CN}.json`（1,318 键）与 `apps/gpui/locales/{en-US,zh-CN}.json`（1,379 键）各自维护导致严重漂移：存在 25 个 Tauri 独有键、41 个 GPUI 独有活跃键、**45 个 GPUI 无引用死键**、32 处 EN / 27 处 ZH 文案分歧，其中 `collection.preview.batch_install_partial` 连插值变量都不一致（`{{skipped}}` 缺失），`app.custom_badge` 在 Tauri 为 `"Draft"` 而 GPUI 为 `"Maintained"`。
2. `apps/gpui/src/theme/tests.rs:48-408` 宣称验证 `palette.rs` 与 `tokens.css` 一致，实则断言测试文件内硬编码十六进制常量，修改 `tokens.css` 不会触发任何告警；`DEFAULT_ICON_BG` 在 `yezi-model`、`tokens.ts`、`palette.rs` 三处重复定义。

## 生产入口

- `assets/locales/{en-US.json,zh-CN.json}`（新增）
- `apps/tauri/src/{i18n.ts,i18n.test.ts,locales/,styles/tokens.css}`、`apps/tauri/{vite.config.ts,vite.demo.config.ts}`
- `apps/gpui/src/{i18n.rs,theme/palette.rs:1-30,theme/tests.rs:45-415}`、`apps/gpui/locales/`

行号按 `712eed82` 定位，实施时核对当前文件与引用。

## 实施范围

25 独立验收。若稳定版自更新仍待平台验证，先合并现有文案。后续 25 新增键直接使用共享资源，不重建壳内语言包。

1. **Locale 单一真源**：
   - 将两套 Locale 合并至 `assets/locales/{en-US.json,zh-CN.json}`，逐一消歧 32 EN / 27 ZH 文案分歧（遵循 `CONTEXT.md` 领域术语规范），修复 `collection.preview.batch_install_partial` 插值变量，并彻底删除 45 个经 `rg` 确认全仓零引用的死键；
   - 删除 `apps/tauri/src/locales/` 与 `apps/gpui/locales/`；
   - 更新 Tauri `i18n.ts`（确保 `vite.config.ts` / `vite.demo.config.ts` 与 Vitest 可正常导入 `../../../assets/locales/*.json`）与 GPUI `i18n.rs`（`include_str!("../../../assets/locales/...")`）；
   - 在 `i18n.test.ts` 与 GPUI 单测补充 `{{var}}` 占位符集合双语一致与无死键/无旧目录回归断言。
2. **Design Token 真实校验**：
   - 改造 `apps/gpui/src/theme/tests.rs` 直接读取并解析 `apps/tauri/src/styles/tokens.css` 中的 `:root`（浅色）与 `[data-theme="dark"]`（深色）CSS 变量，逐项断言与 `palette.rs` / `scale.rs` 数值一致（彻底移除硬编码十六进制副本）；
   - GPUI `palette.rs` 删除自写 `DEFAULT_ICON_BG` 常量，改为复用 `yezi_core::github::DEFAULT_ICON_BG`。

## 实施验收清单

- [ ] 全仓仅存一份 `assets/locales/{en-US.json,zh-CN.json}`，双语键集 0 差异、全部 `{{var}}` 插值占位符 0 差异，45 个历史死键已清理且无悬空引用。
- [ ] 修改 `tokens.css` 任意主题色值后运行 `cargo test --locked -p yezi-gpui -- theme::tests` 能真实触发失败（验证非自证测试）。
- [ ] `cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo` 全部通过。

## 边界与交付

遵守 `AGENTS.md` 规范：共享资源放 `assets/`，工作区根目录保持干净。

## Comments
