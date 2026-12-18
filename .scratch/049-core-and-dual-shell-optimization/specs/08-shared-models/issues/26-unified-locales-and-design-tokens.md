# Issue 26 · 合并单源 `assets/locales/`、清理已证实死键与真校验 `tokens.css`

Status: resolved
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
   - 将两套 Locale 合并至 `assets/locales/{en-US.json,zh-CN.json}`，逐一消歧 32 EN / 27 ZH 文案分歧（遵循 `CONTEXT.md` 领域术语规范），修复 `collection.preview.batch_install_partial` 插值变量，并仅删除经逐项静态引用和动态家族核实的历史死键；
   - 删除 `apps/tauri/src/locales/` 与 `apps/gpui/locales/`；
   - 更新 Tauri `i18n.ts`（确保 `vite.config.ts` / `vite.demo.config.ts` 与 Vitest 可正常导入 `../../../assets/locales/*.json`）与 GPUI `i18n.rs`（`include_str!("../../../assets/locales/...")`）；
   - 在 `i18n.test.ts` 与 GPUI 单测补充 `{{var}}` 占位符集合双语一致与无死键/无旧目录回归断言。
2. **Design Token 真实校验**：
   - 改造 `apps/gpui/src/theme/tests.rs` 直接读取并解析 `apps/tauri/src/styles/tokens.css` 中的 `:root`（浅色）与 `[data-theme="dark"]`（深色）CSS 变量，逐项断言与 `palette.rs` / `scale.rs` 数值一致（彻底移除硬编码十六进制副本）；
   - GPUI `palette.rs` 删除自写 `DEFAULT_ICON_BG` 常量，改为复用 `yezi_core::github::DEFAULT_ICON_BG`。

## 实施验收清单

- [x] 全仓仅存一份 `assets/locales/{en-US.json,zh-CN.json}`，双语键集 0 差异、全部 `{{var}}` 插值占位符 0 差异，43 个已证实的历史死键已清理且无悬空引用（复核后不以估算的 45 凑数）。
- [x] 修改 `tokens.css` 中任意共享主题色值后运行 `cargo test --locked -p yezi-gpui -- theme::tests` 能真实触发失败（验证非自证测试）。
- [x] `cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo` 全部通过。

## 边界与交付

遵守 `AGENTS.md` 规范：共享资源放 `assets/`，工作区根目录保持干净。

## Comments

### 实施记录

- 在 S06 与 23 签收后的 `3ec96b36` 冻结双壳基线：GPUI 1,384、Tauri 1,333 个叶键，共 1,409 个。实际共享键文案差异为 EN 38 / ZH 31，不以旧说明的数量作为删除指标。以 Tauri 稳定版可见文案和 `CONTEXT.md` 为优先；例如维护应用徽章统一为 `Maintained`。逐项检查历史绝对键与有限动态构造后仅删除 43 个已证实无引用的键，保留未纳入该证据集的键，例如 `uninstall_review.uncertain_help`。`tests/fixtures/retired-locale-keys.txt` 枚举删除范围；没有以旧“45”凑数。新增一套双语兴趣搜索别名后，两个共享字典各 1,367 键，键集及插值集合差异均 0。
- GPUI 静态嵌入共享 JSON；Tauri 保持 18 的按需字面量导入，默认/启动设置回退时限没有改。保留 22 启动语言行为及 23/25 实际用到的已发布键；实测两种语言的 `seed_{relation}`、趋势榜及更新/配额占位符，不把动态键当死键。`batch_install_partial` 统一传递 `success/failed/skipped`，Tauri 中途已安装的应用只记录跳过而不会发出二次安装；测试分别断言失败/跳过计数与实际安装回调调用次数。GPUI 原 `Interest directions` 全词在首版候选实际失败；Tauri 原稳定同一查询也不命中。最终可见英文保留 `Interests`，两壳都从一条共享别名命中原短语，无关查询不命中。
- 真实从源码树读 `apps/tauri/src/styles/tokens.css`，在 `:root`/`[data-theme="dark"]` 解析别名、RGB/RGBA、主题阴影色、圆角和字号/权重。全文件 83 个命名变量；共享映射按真实 GPUI palette/radii/scale 比较，仅明确无 GPUI 对应值的 Web 字体栈、布局、动效及 popover 专用阴影排除，未知变量需显式归类。底色渐变字符串沿 `yezi-model → yezi-catalog → yezi-core → GPUI` 单一复用；实际检查 GPUI 渐变两端。此前旧内嵌主题测试成功不代表它读过 CSS。

### 回归复测

- 从仓库 `cargo test --locked -p yezi-core --test architecture_guards static_assets_stay_single_source -- --exact`；在**独立源码快照**把 `assets/locales/en-US.json` 原字节复制入 `apps/gpui/src/theme/26-renamed-locale.bin`，同命令须报告该具体文件，删测试夹具后须恢复绿。旧 Core 路径守卫在删除旧 locale 目录后的快照红于缺失路径，更新为保护唯一共享根和原目录不存在。
- 在**独立源码快照**运行 `cargo test --locked -p yezi-gpui -- theme::tests::css_tokens::shared_css_tokens_match_both_gpui_palettes_and_scales --exact`。分别实际修改浅色 `--bg-canvas #F7F8F8 → #F6F8F8`、深色 `#1A1A1E → #1B1A1E`、`--font-weight-medium 510 → 511`、`--bg-acrylic-dialog` 指向不存在的别名；各自必须失败到对应规则和字段。仅在 CSS 注释提到替换值必须保持通过。最后恢复原字节并重跑。
- 使用实际 Vitest 文档：删除一侧 `batch_install_partial` 的 `{{skipped}}`、在两侧同时删除 `featured.reason.seed_forked` 或同时恢复 `modal_copy.rescan`，三条各自确实失败（不是只对压根不用的测试构造做断言）。

### 云端门禁

- 最终 Linux 冻结源码：Core 架构 24/24；GPUI 以 `cargo test --locked -p yezi-gpui --no-run` 真编译并从固定 ELF 完整执行，477 通过、0 失败；3 个仓库既有的 ignored，按 `AGENTS.override.md` 仅过滤 3 个云端 Unix socket 测试。主题子集 10/10、i18n 13/13；`cargo fmt --all -- --check` 及 GPUI `clippy --all-targets -- -D warnings` 均退出 0。真实 CSS 原样、注释、恢复各 1/1；浅色、深色、字重和别名各退出 101 且原文件逐字节恢复。
- `pnpm --dir apps/tauri check --maxWorkers=1` 含 TypeScript，Vitest 183 文件 1964/1964；`build`/`build:demo` 各退出 0。实际构建产物 EN 58.37 kB、ZH 58.22 kB，为独立异步分块（旧基线分别 56.59/56.56 kB），没有将词典移入入口包。三条 JSON 负向变异与旧设置查询退出 1；新查询和恢复后的词典检查退出 0。
- GPUI 是 Linux 测试平台离屏运行，前端是 Vitest/打包产物；未跑 Windows/macOS 原生壳或原生 WebView，不做跨平台渲染签收声明。
- 实现与关联验证提交：`88b2fbd8`。
