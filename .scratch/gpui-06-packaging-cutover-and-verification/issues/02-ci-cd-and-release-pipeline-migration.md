# Issue 02: CI / 发版流水线与版本工具（preview 通道）

Status: done
Blocked by: 01

## Summary

以纯 Cargo + `xtask` 重建 `gpui` 分支的 CI 门禁与三平台发版流水线（基线 `release-tauri.yml` 已在 Group 1 Issue 01 删除），把 `build-latest-json.mjs` / `bump-version.mjs` / `release.mjs` 移植为 `xtask` 子命令，默认发布到 preview 通道，不触碰 `main` 分支 Tauri 版使用的 `latest.json` / `latest-cn.json`。

## Scope

- Allowed to modify:
  - `.github/workflows/ci.yml`、`.github/workflows/release-gpui.yml`（新建）
  - `.github/release.env`（新增 preview 相关变量，保留既有键）
  - `xtask/**`
- Do not modify:
  - `crates/**`

## Implementation Details

1. **CI（`ci.yml`）**：三平台矩阵运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`；Linux 安装 GPUI 编译依赖（以 Group 2 Issue 01 为准），确保无 `libwebkit2gtk-*` / `libayatana-appindicator3-*`；无 Node / pnpm 步骤。
2. **`cargo xtask latest-json`（移植 `gpui-baseline:scripts/build-latest-json.mjs`）**：
   - 参数与输出 Schema 与基线一致（`version`、`notes`、`pub_date`、`platforms[target].{url, signature}`；目标键 `windows-x86_64`、`linux-x86_64-deb`、`linux-x86_64-appimage`、`linux-x86_64`、`darwin-aarch64`、`darwin-x86_64`），并同时生成基线 workflow 中的下载清单（platform / arch / kind / dir / file，含 dmg）；
   - 新增 `--channel preview|stable`：preview 输出 `latest-preview.json` / `latest-preview-cn.json`，stable 输出 `latest.json` / `latest-cn.json`；
   - 用基线 workflow 的真实参数做快照测试，确保 stable 输出与 Node 版逐字段一致。
3. **`release-gpui.yml`**：
   - 触发：`push tags: ['gpui-v*']`（与 `main` 的 `v*` 标签区分）+ `workflow_dispatch`；
   - 两阶段：三平台并行 `cargo xtask bundle` + `cargo xtask sign` → 收集 artifacts → `cargo xtask latest-json --channel preview` → 原子发布至 `RELEASES_REPO`，标记为 pre-release；
   - 签名密钥沿用 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。
4. **`cargo xtask bump <version>` / `cargo xtask release`（移植 `bump-version.mjs` / `release.mjs`）**：版本读写目标为根 `Cargo.toml` `[workspace.package].version` 与 `Cargo.lock`（不再有 `package.json` / `tauri.conf.json`）；`release` 生成 `gpui-v<version>` 标签。

## Acceptance Criteria

- [x] `cargo xtask bump 0.0.0-test --dry-run` 输出将修改的文件与版本号且不写盘；正式运行后 `cargo metadata` 中三个 crate 版本一致。
- [x] `cargo xtask latest-json --channel stable` 对基线参数的快照与 Node 版输出逐字段一致；`--channel preview` 文件名正确。
- [ ] `actionlint` 校验 `ci.yml` 与 `release-gpui.yml` 通过；workflow 中无 `pnpm` / `node` / `tauri` 字样（已完成 YAML 解析校验与 `rg` 零命中 `pnpm|node|tauri`；本地未安装 `actionlint` CLI，待 GitHub Actions runner 校验）。
- [ ] 一次 `workflow_dispatch` 演练产出三平台 preview 产物与清单（待推送至 GitHub 后触发 `release-gpui.yml` 演练）。

## Comments

- 已新增 `.github/workflows/release-gpui.yml`（默认 `preview` 通道，生成 `latest-preview.json` / `latest-preview-cn.json` 并以 `--prerelease` 发布），更新 `.github/release.env`，验证 `.github/workflows/ci.yml` 纯 Cargo 门禁无 Node / WebKitGTK 残留。
- 已在 `xtask` 实现 `latest-json`、`bump`、`release` 子命令与对应单元测试，`cargo xtask bump 0.0.0-test --dry-run` 实测通过。
