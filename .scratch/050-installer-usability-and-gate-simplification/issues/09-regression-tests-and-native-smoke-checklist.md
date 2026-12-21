# Issue 09: 回归测试收敛与真机冒烟验收清单

Status: ready-for-human
Blocked by: 01, 02, 03, 04, 05, 06, 07, 08

## 背景与痛点

048 遗留了大量针对“过度门禁”的反向测试断言（例如断言 32 位便携包被 DLL 检查拒绝、断言 MSI 静默失败不回退向导、断言 `system_detected` 自动更新被 `same_build_line` 拦截、断言便携目录改动一个文件就拒绝升级卸载），同时缺乏轻量、可落地的真机冒烟验收流程，导致合入前没有真机把关。

本工单负责：
1. 清理与更新与新易用性契约冲突的旧测试断言，同时**锁死所有必须保留的安全底线测试**；
2. 补齐针对本次真实踩坑场景的端到端自动化回归；
3. 输出并执行一份 15 分钟可跑完的**真机冒烟验收清单**（重点覆盖 Windows 真机，附 macOS/Linux 对照项）。

## 修改范围

- `crates/yezi-core/src/installer_e2e_tests.rs`
- `crates/yezi-core/src/installer_e2e_windows_handoff.rs`
- `crates/yezi-desktop/src/installer/*_tests.rs`
- `crates/yezi-assets/src/eval_tests.rs`
- `apps/tauri/src/**/*.test.ts*`
- `apps/gpui/src/**/*tests*.rs`
- `.scratch/050-installer-usability-and-gate-simplification/verification.md`（新建，记录全量测试与真机验收结果）

## 实施要求

1. **安全底线回归锁死（必须继续通过）**：
   - 官方 SHA-256 不匹配（`Tampered`）坚决阻断安装与打开；
   - 无官方 SHA-256 资产默认触发确认门禁，不静默安装；
   - ZIP/Tar 路径穿越（`../`）、符号链接越界写、归档炸弹配额继续拦截；
   - 外部包管理器（Scoop / Homebrew / Flatpak / Snap / Nix）目录继续保护，不盲目覆写；
   - 外部自定义目录绝不被 `rm -rf`，删除目标自身为符号链接/目录联接时依然拦截；
   - 下载首次取消生效、HTTP 响应头空闲超时、大包持续慢速传输不被误杀继续通过。
2. **真实易用性场景回归补齐**：
   - `system_import`（`asset_name = "system_detected"`）自动更新选包成功（复现 `T3-Code-0.1.17-x64.exe` 场景）；
   - 上游改名后自动更新平滑命中；显式选择其他本机可用格式成功；
   - Setup EXE 缺少 `CompanyName`/`InternalName` 或注册表名含版本号时退出 `0` 正常记账；
   - MSI `/qn` 返回 `1603` 自动回退交互向导；
   - 便携目录文件被修改后可正常升级（保留用户配置）与卸载；
   - 历史记录 / 扫描导入 / 自更新后的 Windows 应用可在用户确认后调用官方卸载程序；
   - Windows 文件带 `Zone.Identifier` ADS、祖先含重解析点、大体积（>256MB）文件正常流转；
   - 跨盘卸载（如应用在非数据目录所在盘符）正常完成，卸载不写入 `<data_dir>/quarantine/`，升级成功后目录旁不留 `.yezi-*-recovery-*` 残留。
3. **工作区全量门禁**：
   - `cargo fmt --all -- --check`
   - `cargo clippy --locked --workspace --all-targets -- -D warnings`
   - `cargo test --locked --workspace --no-fail-fast`
   - `pnpm check && pnpm build && pnpm build:demo`
   - `git diff --check`
4. **真机冒烟验收清单（由维护者在真机逐项勾验并写入 `verification.md`）**：
   - **W1（扫描导入应用更新）**：导入一个已装的 GitHub 开源桌面软件（如 `T3-Code` 或同类 Electron Setup EXE），一键点击更新并完成安装与启动。
   - **W2（系统级 MSI 安装 + 卸载）**：在普通用户下安装一个需要 UAC 的开源 MSI 应用，验证自动弹向导/UAC 完成安装、正常启动、随后在 YeZi 内预览并成功卸载。
   - **W3（便携 ZIP 安装 + 改配置 + 升级 + 跨盘卸载）**：在非 C 盘（或自定义目录）安装一个便携版应用（含多 DLL 或 Electron/Qt），启动后修改其配置/让应用写入同目录文件，再执行原地升级验证配置保留且目录旁不留 `.yezi-*-recovery-*`，最后执行卸载验证跨盘成功、空间立即释放且不写入 `.yezi` / `quarantine/`。
   - **W4（单文件 CLI 工具）**：安装/纳管一个单文件 `.exe`（如 `jbgit`/`yt-dlp`），验证终端启动、原地升级与卸载不伤及同目录其他文件。
   - **W5（自更新后卸载）**：触发或模拟一个已装应用在 YeZi 外部发生版本变化/文件哈希变化后，验证在 YeZi 中仍能正常升级或调用官方卸载程序。
   - **M1 / L1（macOS / Linux 对照，按可用环境实测）**：macOS `.dmg`/`.app` 安装升级卸载；Linux `.deb` / `AppImage` / `.rpm` 安装更新与卸载。

## 验收标准

- [x] 所有安全底线回归与新增易用性回归 100% 通过。
- [x] Rust 与前端全量门禁命令（fmt / clippy / test / pnpm check / build / build:demo）零警告零失败。
- [ ] 真机冒烟清单 W1–W5 已实际在 Windows 真机跑通并记录在 `verification.md`（不以纯云端单测冒充真机验收）。

## Comments

- 自动化部分已完成，结果与回归覆盖对照见 `verification.md`。新增 `a_download_larger_than_256_mib_is_verified_and_proved`（257 MiB 文件的下载校验与文件凭据）；其余场景的回归已在工单 01–08 中随改动补齐或改写，旧的“过度门禁”反向断言已随对应工单更新。
- 全量门禁时 Linux 交叉 clippy 发现 `appx_receipt::Binding::is_current` 的 cfg 与调用方（`any(windows, feature = "deb-fixture")`）不一致，已对齐。
- 状态改为 `ready-for-human`：W1–W5 与 M1/L1 真机冒烟必须由维护者在真机执行并记录在 `verification.md` 的表格中，自动化测试不能代替。
