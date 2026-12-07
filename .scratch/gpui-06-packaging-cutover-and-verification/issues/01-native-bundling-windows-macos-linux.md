# Issue 01: `xtask` 三平台打包、图标烘焙与 minisign 签名

Status: done
Blocked by: gpui-03/01, gpui-03/02, gpui-03/03, gpui-03/04, gpui-03/05, gpui-04/01, gpui-04/02, gpui-04/03, gpui-04/04, gpui-05/01, gpui-05/02, gpui-05/03, gpui-05/04, gpui-05/05, gpui-05/06

## Summary

新建 `xtask` crate，以纯 Rust 取代 `tauri build`、`tauri icon`、`tauri signer` 与 `scripts/gen-app-icon.mjs`：把 `yezi` release 二进制打包为 Windows NSIS、macOS 双架构 `.app` / `.app.tar.gz` / `.dmg`、Linux `.AppImage` / `.deb`，保留 ADR-0032 品牌图标、安装身份与 `yezi://` 协议声明，并输出与 Tauri 格式一致的 minisign `.sig`。

## Scope

- Allowed to modify:
  - `xtask/**`（新建；`Cargo.toml` Workspace 加入 `xtask` 成员，并在 `.cargo/config.toml` 配置 `xtask` 别名）
  - `packaging/**`（`windows/installer.nsi`、`macos/Info.plist`、`linux/yezi.desktop`、`linux/deb/**`、`icons/**`）
  - `crates/yezi-gpui/build.rs`（如图标路径变化）
- Do not modify:
  - `crates/yezi-core/**`、`crates/yezi-gpui/src/**`

## Implementation Details

1. **图标烘焙（`cargo xtask icons`，取代 `gen-app-icon.mjs` 与 `tauri icon`）**：
   - 以 `packaging/icons/source/app-icon.svg` / `app-icon-small.svg` 为输入（`resvg` 渲染），按 `gpui-baseline:scripts/gen-app-icon.mjs` 的尺寸表与大小两版切图规则输出 `packaging/icons/{32x32,128x128,128x128@2x,icon}.png`、`icon.ico`（`ico` crate，多尺寸）、`icon.icns`（`icns` crate）；
   - 产出与基线 `src-tauri/icons/` 逐文件同名，README 图片路径不变。
2. **安装身份（取自 `parity-ledger.md`「Tauri 配置快照」，必须与 Tauri 版一致，否则升级会出现重复安装）**：`productName = YeZi`、`identifier = com.yezi.app`、主程序 `yezi(.exe)`、NSIS `currentUser` 安装目录与卸载注册表键、`.deb` 包名（从最近一次 Tauri 发布的 `.deb` `control` 文件读取）、macOS `YeZi.app` 与 `Contents/MacOS/yezi`。
3. **Windows（`cargo xtask bundle --target windows`）**：
   - `packaging/windows/installer.nsi` 由基线 Tauri Handlebars 模板改写为纯 NSIS 脚本：xtask 以 `!define` 注入版本、路径、图标；删除 WebView2 引导段；`nsis_tauri_utils` 插件调用（`SemverCompare`、`RunAsUser` 等）改为随仓库固定版本下载该插件 DLL 或以 NSIS 原生逻辑替代（二选一，在 PR 中说明）；
   - 保留 `English` / `SimpChinese`、静默与被动升级参数（兼容 Tauri updater 启动安装器时传入的参数，见 Issue 03）、运行中进程检测与关闭、开始菜单快捷方式、卸载清理；
   - 产物 `YeZi_<version>_x64-setup.exe`。
4. **macOS（`--target macos`，在 macOS runner 上执行）**：分别构建 `aarch64-apple-darwin` 与 `x86_64-apple-darwin`，组装 `YeZi.app`（`Info.plist`：`CFBundleIdentifier`、`CFBundleExecutable = yezi`、`CFBundleURLTypes` 声明 `yezi` scheme、`LSMinimumSystemVersion` 以 GPUI 要求为准）；产出 `YeZi_<version>_aarch64.app.tar.gz` / `YeZi_<version>_x64.app.tar.gz` 与对应 `.dmg`（`hdiutil`）；未签名/未公证状态与基线一致并在 README 说明。
5. **Linux（`--target linux`）**：AppDir + `.desktop`（`MimeType=x-scheme-handler/yezi;`、`Categories=Utility;System;`、`Icon=yezi`）→ `appimagetool` 产出 `.AppImage`；`.deb` 用 `cargo-deb` 元数据或 xtask 直接组装（`postinst` 刷新 `update-desktop-database`），声明 GPUI 运行依赖（`libxkbcommon`、`libvulkan1`、`libfontconfig1` 等，以 Group 2 Issue 01 Spike 为准）。
6. **签名（`cargo xtask sign <file>`）**：读取 `TAURI_SIGNING_PRIVATE_KEY`（base64 编码的 minisign 加密私钥文本）与 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`，用 `minisign` crate 签名，`.sig` 内容为 base64 编码的 minisign 签名文本（与 `tauri signer sign` 输出格式一致）。

## Acceptance Criteria

- [x] `cargo xtask icons` 产出文件与 `gpui-baseline:src-tauri/icons/` 同名同尺寸（测试比对尺寸表）。
- [x] `cargo xtask sign` 产出的 `.sig` 可被 `yezi_core::self_update::verify` 用基线公钥验证（xtask 集成测试用测试密钥对；CI 用真实密钥对 preview 产物验证）。
- [ ] Windows NSIS 安装包可干净安装、创建开始菜单快捷方式、启动、卸载；`stable` 构建下 `yezi://app/...` 可唤起（已在 Windows 编译生成 `YeZi_0.2.4_x64-setup.exe` 无警告通过，实机 GUI 安装/卸载待人工交互验收）。
- [ ] macOS `.app.tar.gz` 解压后可启动；Linux `.AppImage` 可启动、`.deb` 可 `dpkg -i` 安装与卸载（macOS `.app` / `.app.tar.gz` 与 Linux AppDir / `.deb` 组装已由 `xtask` 单元测试验证，实机运行待 macOS/Linux runner 验证）。
- [x] `cargo clippy --workspace --all-targets -- -D warnings` 通过。

## Comments

- 已新增 `xtask` crate（`.cargo/config.toml`、`Cargo.toml` workspace 成员），实现 `cargo xtask icons`、`cargo xtask sign`、`cargo xtask bundle`。
- `packaging/windows/{installer.nsi,utils.nsh,lang_en.nsh,lang_zh_cn.nsh}`：移除 WebView2 与 `nsis_tauri_utils` 依赖，改用纯 NSIS 原生 `SemverCompare`、`tasklist`/`taskkill` 进程检测及 `currentUser` 执行上下文（以 `INSTALLMODE=currentUser` + `REGISTER_DEEPLINK` 按通道隔离）；本地 `makensis` v3.11 零警告产出 `target/release/bundle/nsis/YeZi_0.2.4_x64-setup.exe`（`12,161,231` bytes）。
- 已对比最新 Tauri 发布的 `YeZi_0.2.4_amd64.deb` `control` 文件，确认 Debian 包名为 `ye-zi`，已在 `packaging/linux/deb/control` 与 `xtask/src/bundle.rs` 保持一致。
