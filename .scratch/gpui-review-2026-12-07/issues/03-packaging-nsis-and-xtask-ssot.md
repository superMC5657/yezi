# Issue 03: Windows NSIS Identity/Isolation, `xtask` SSOT & Linux Packaging

Status: resolved
Batch: Batch 2 (Packaging & `xtask`)
Severity: Critical (S-01, S-03, S-30, S-31, S-32, G6-a5, G6-c2, G6-c3, G6-c5, G6-c6, G6-c7)
Exclusive Files:
- `xtask/src/bundle.rs`
- `xtask/src/workspace.rs`
- `xtask/src/latest_json.rs`
- `xtask/src/release.rs`
- `xtask/src/icons.rs`
- `packaging/windows/installer.nsi`
- `packaging/windows/utils.nsh`
- `packaging/windows/lang_en.nsh`
- `packaging/windows/lang_zh_cn.nsh`
- `packaging/linux/deb/prerm`
- `packaging/linux/deb/postrm`（新增或调整）

## Findings

1. **[CRITICAL] Preview 通道 Windows 卸载器会误删 Stable 用户数据**（S-01, G6-c3）
   - `xtask/src/bundle.rs:156`、`xtask/src/workspace.rs:6`、`packaging/windows/installer.nsi:572-575`：`xtask bundle` 无条件传入 `-DBUNDLEID=com.yezi.app`（忽略 `channel`），导致卸载 GPUI `preview` 版本并勾选「删除应用数据」时，删除 `stable` 的 `%APPDATA%\com.yezi.app` 与 `%LOCALAPPDATA%\com.yezi.app`，却遗留 `com.yezi.app.preview`。
2. **[CRITICAL] Windows NSIS `MANUFACTURER`（`superMC` vs Tauri v0.2.4 的 `yezi`）不匹配，破坏 Tauri → GPUI 覆盖升级身份**（G6-c2）
   - `tauri-bundler` v2 从 `com.yezi.app` 提取 `"yezi"` 写入 `HKCU\Software\yezi\YeZi`；`xtask/src/workspace.rs:7` + `xtask/src/bundle.rs:143` + `packaging/windows/installer.nsi:31, 92-93, 286-291, 583-587` 改为 `superMC`，导致自定义目录用户重复安装、`PageLeaveReinstall` 拼出损坏 `_?=` 参数、旧注册表键孤留。
3. **`xtask` 多处硬编码违背 `config.toml` SSOT & `poll_ci_completion` 无超时**（S-03, S-32, G6-a5）
   - `xtask/src/workspace.rs:6, 10`、`xtask/src/latest_json.rs:158, 198` 硬编码 `BUNDLE_ID`、`HOMEPAGE`、`https://gh-proxy.com/`，未从根 `config.toml` 读取。
   - `xtask/src/release.rs:235-257` `poll_ci_completion` 无超时且吞掉 `gh` 错误。
   - `xtask/src/icons.rs:8-10, 161-167` `--svg-only` 仅校验不写出 SVG，与注释不符。
4. **Windows NSIS 维护页、`SemverCompare` 与 `taskkill` 缺陷**（S-30, G6-c5, G6-c6）
   - `installer.nsi:170-195, 206-208, 248`、`lang_en.nsh:10-11`、`lang_zh_cn.nsh:10-11`：将 `SemverCompare` 返回码 `1`/`-1` 当版本号打印，`/P` 误读非 HWND `$R2`。
   - `packaging/windows/utils.nsh:102-112, 147-156`：被动升级 `taskkill` 后未复检进程退出。
5. **Linux `.deb` 与 hicolor 图标路径缺陷**（S-31, G6-c7）
   - `packaging/linux/deb/prerm:1-7` 在 `.desktop` 删除前执行 `update-desktop-database`（应迁至 `postrm`）。
   - `xtask/src/bundle.rs:549, 665` 将 256×256 PNG 放进 `256x256@2/apps/yezi.png`（规范要求 512×512 或放回 `256x256/apps/yezi.png`）。

## Acceptance Criteria

- [x] `xtask` 根据 `[app].channel` 与 `[app].identifier` 正确传入 Windows NSIS `BUNDLEID`（`preview` 为 `com.yezi.app.preview`，`stable` 为 `com.yezi.app`），同时保证覆盖升级时兼容读取旧稳定版身份而不误删 `stable` 数据。
- [x] `MANUFACTURER` 在 `stable` 升级路径与 Tauri v0.2.4 一致（`yezi`，或迁移逻辑同时兼容读取 `HKCU\Software\yezi\YeZi`），修复 `PageLeaveReinstall` 的 `_?=` 与注册表孤留问题。
- [x] `xtask` 从 `config.toml` 读取 `[app].identifier`、`[site].web_base_url`、`[network].default_mirror_url`；`poll_ci_completion` 增加超时及错误上抛；对齐 `xtask/src/icons.rs` `--svg-only` 行为或注释。
- [x] 修复 NSIS 维护页版本展示（展示真实已装版本号而非 `1`/`-1`）、`/P` HWND 传递与 `taskkill` 后进程退出等待循环。
- [x] 将 `update-desktop-database` 迁入 `packaging/linux/deb/postrm`；修正 Linux hicolor 256×256 图标存放路径。
- [x] `cargo test -p xtask` 与 `cargo clippy -p xtask --all-targets -- -D warnings` 通过（若本机有 `makensis` 则附加脚本编译校验）。

## Comments

- 改动：`xtask/src/workspace.rs` 新增 `AppIdentity`（从 `config.toml` 读取 `[app].identifier/channel`、`[site].web_base_url`、`[network].default_mirror_url`），移除 `BUNDLE_ID`/`MANUFACTURER`/`HOMEPAGE` 硬编码；`bundle.rs` 传入 `-DBUNDLEID=<effective_identifier>`（preview → `com.yezi.app.preview`）、`-DMANUFACTURER=yezi`（按 tauri-bundler 取标识第二段）及配置的 homepage；macOS plist 用配置标识。`latest_json.rs` 默认镜像前缀取自配置。`release.rs` `poll_ci_completion` 增加 60 分钟超时，`gh` 连续 5 次失败上抛错误。`icons.rs` `--svg-only` 注释对齐为「仅校验不写出」。
- NSIS：默认 `MANUFACTURER` 改为 `yezi`；新增 `ReadPreviousInstallDir`（`yezi` 键 → 旧 `superMC` 键 → `InstallLocation` 去引号），`_?=` 仅在目录非空时附加；安装时清理孤留 `Software\superMC\YeZi`；维护页用 `$R5` 展示真实已装版本；`/P` 模式不再对非 HWND 调用 `NSD_GetState`；`utils.nsh` 被动/静默模式 `taskkill` 后循环复检（最多 10 次，失败则提示并中止），交互模式同样复检。
- Linux：`update-desktop-database`/`gtk-update-icon-cache` 迁至新增 `packaging/linux/deb/postrm`（`prerm` 置为空操作），`.deb` 打包写入 `postrm`；hicolor 256px 图标改放 `256x256/apps/yezi.png`，两处映射合并为 `LINUX_HICOLOR_ICONS`。
- 验证：`cargo test -p xtask`（8 passed，含新增 identity 单测）、`cargo clippy -p xtask --all-targets -- -D warnings` 通过。环境限制：本机无 `makensis`，未做 `installer.nsi` 编译校验。
