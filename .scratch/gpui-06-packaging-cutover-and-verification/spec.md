# Feature Spec (Group 6): xtask 三平台打包、发版流水线、通道切换与全量回归

> 状态：Implemented（Issue 01/02/04 已完成；Issue 03 数据库夹具自动化验证已通过，stable 通道切换待维护者决策与三平台 CI/实机手测）
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 前置依赖：Group 3、Group 4、Group 5 全部完成
> 关联契约：`CONTEXT.md`、`AGENTS.md`、`docs/adr/0001`（将被 `ADR-0035` 取代）、ADR-0032（品牌图标）、ADR-0034（统一配置中枢）、`parity-ledger.md` 中的「Tauri 配置快照」、`gpui-baseline:.github/workflows/release-tauri.yml`、`gpui-baseline:scripts/*.mjs`。

---

## 1. 目标

`gpui` 分支自 Group 1 起已无 Tauri / React / Node，本组把它推到「可独立发版」：

1. **`xtask` 取代 Node 脚本与 `tauri build`**：`cargo xtask bundle|sign|latest-json|bump|release|icons`，产出与基线发布体系兼容的 Windows NSIS `.exe`、macOS 双架构 `.app.tar.gz` + `.dmg`、Linux `.AppImage` + `.deb` 及 minisign `.sig`，并生成双清单；
2. **CI / 发版流水线**：纯 Cargo；默认发布到 **preview 通道**（`latest-preview*.json`），与 `main` 分支的 Tauri 稳定版发布互不干扰；
3. **通道切换与升级桥（显式决策项）**：把 `[app].channel` 切到 `stable` 即接管 Tauri 版用户（同一数据目录、同一清单、同一安装位置），需通过 Tauri→GPUI 升级桥验证后由维护者决定执行；
4. **文档与门禁闭环**：`ADR-0035`、`CONTEXT.md` / `AGENTS.md` / `docs/*.md` 同步，`parity-ledger.md` 零未处理行，性能基准记录。

---

## 2. Issue 拆分与依赖

```text
[01 xtask 三平台打包、图标烘焙与 minisign 签名]
                │
                ▼
[02 CI / 发版流水线与版本工具（preview 通道）]
        ┌───────┴───────┐
        ▼               ▼
[03 stable 通道切换   [04 ADR-0035、文档收敛
 与 Tauri 升级桥]      与全量回归/性能门禁]
```

1. [`01-native-bundling-windows-macos-linux.md`](./issues/01-native-bundling-windows-macos-linux.md)（`ready-for-agent`，`Blocked by: gpui-03/*, gpui-04/*, gpui-05/*`）
2. [`02-ci-cd-and-release-pipeline-migration.md`](./issues/02-ci-cd-and-release-pipeline-migration.md)（`ready-for-agent`，`Blocked by: 01`）
3. [`03-stable-channel-switch-and-tauri-upgrade-bridge.md`](./issues/03-stable-channel-switch-and-tauri-upgrade-bridge.md)（`ready-for-human`，`Blocked by: 02`）
4. [`04-docs-adr-0035-and-full-regression-gates.md`](./issues/04-docs-adr-0035-and-full-regression-gates.md)（`ready-for-agent`，`Blocked by: 02`）

---

## 3. 整体验收标准

- 三平台安装包可安装、启动、（stable 构建）响应 `yezi://` 深链，并通过 `yezi_core::self_update` 验签；
- preview 发版只更新 `latest-preview*.json`，不改动 `latest*.json`；
- 仓库内零 Node / Tauri 残留：无 `package.json`、`pnpm-*`、`tauri.conf.json`、`@tauri-apps/*`，`Cargo.lock` 无 `tauri*` / `wry` / `tao`；
- 性能基准对照 ADR-0001 目标（常驻内存 `<= 80MB`、冷启动 `<= 1.8s`、安装包 `<= 15MB`）实测记录，未达标项写明差距与原因；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿。
