# 050 验证记录

工单 01–08 的提交（main）：

| 工单 | 提交 |
| --- | --- |
| 01 选包排序与显式选择 | `d3ef305d` |
| 03 Windows 文件与二进制校验放宽 | `5bc632d7` |
| 02 Windows 外部安装器与记账 | `6644732c` |
| 04 便携目录与单文件生命周期 | `aaaa864d` |
| 05 官方卸载程序与外部应用移除 | `ca179250` |
| 06 取消隔离区与 `.yezi` 备份囤积 | `4934c980` |
| 07 Linux / macOS 对齐 | `deaa2b2f` |
| 08 双壳 UI 反馈与逃生出口 | `ed29e261` |
| 09 回归与验证记录 | `ff348703` |
| 补充：单文件程序被外部删除后重新安装 | `ae4916dc` |
| 补充：新安装目录使用仓库名（冲突回退 ID 哈希名） | `ee64d234` |
| 补充：安装器定位程序记录为普通盘符路径 | `b424a910` |
| 评审修复：050 代码评审（Standards + Spec）全量收敛 | `fix/050-review` |

## 自动化门禁（Windows 10 开发机）

2026-12-21，全部在 main 的工作区上运行：

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | 通过，无告警 |
| `cargo test --locked --workspace --no-fail-fast` | 2020 项通过，0 失败，11 项按设计忽略（需要 musl 工具链等的外部样本） |
| `pnpm check` | 186 个测试文件、1986 项通过（含 lint、类型检查、`cmdAlignment`、`ipcArgsNaming`、`countDisplay`） |
| `pnpm build` / `pnpm build:demo` | 通过（demo 按配置输出到 `yezi-webx/public/live-demo`） |
| `git diff --check` | 通过 |
| x86_64-unknown-linux-gnu 交叉 `cargo clippy -p yezi-desktop [-p yezi-core] --all-targets -- -D warnings` | 通过（zig cc + OpenSSL 存根，仅编译检查，未运行） |

未覆盖：Linux / macOS 测试没有在本机运行；macOS 目标因镜像缺少 `aarch64-apple-darwin` 标准库无法编译检查；`yezi-gpui` / `yezi-tauri` 只在 Windows 上编译与测试。

## 回归覆盖

安全底线（继续通过）：

- 官方 SHA-256 不匹配阻断：`download` / `engine` 中的 `Tampered` 用例，Tauri `InstallActions` 的 `tamper_blocked`。
- 无官方 SHA-256 需确认：`approval::tests`（确认单次有效，资产、版本、目录或操作变化即失效；后台盘点字段不再参与）。
- 归档路径穿越、符号链接越界、归档炸弹：`executor_portable_tests`（`MAX_EXTRACT_TOTAL_BYTES` / `MAX_EXTRACT_ENTRIES`、`../` 与链接条目）。
- 外部包管理器目录不覆写：`plan::detect_external_pm` 相关用例，`bundle::renamed_external_bundle_is_bound_for_two_updates_without_removal_rights`。
- 删除目标本身为符号链接 / 目录联接时拒绝：`leftovers::files::junction_ancestors_are_accepted_but_a_junction_target_is_not`、`reviewed_leftover_directory_is_deleted_only_while_unchanged`。
- 外部应用更新后仍为 `external`，不获得删除权：`installer_e2e_tests` 中外部单文件与外部 `.app` 用例。

本次易用性回归：

- `system_detected` 导入应用自动更新、上游改名、显式选择其他本机格式：`yezi-assets` 排序用例与 `select_asset_for_plan` 用例（工单 01）。
- Setup EXE 缺少版本资源、注册表名含版本号仍按成功退出记账：`external_check::locate` 用例（工单 02）。
- MSI `/qn` 返回 1603 回退交互向导：`platform::windows` 的 `msi_step` 用例。
- 便携目录被应用改写后可升级与卸载、旧版无回执目录可移除：`e2e_yezi_portable_dir_updates_and_uninstalls_after_the_app_rewrites_its_own_files`、`e2e_receiptless_yezi_portable_dir_is_removed_from_its_own_manifest`。
- 历史、扫描导入、自更新后的 Windows 应用调用官方卸载程序：`official_uninstaller_must_be_a_local_program_or_a_product_removal`、`uninstall_result` 退出码用例。
- `Zone.Identifier` ADS、祖先含重解析点、大于 256 MiB 的文件：`download_metadata_streams_pass_but_hidden_payload_streams_do_not`、`junction_ancestors_are_accepted_but_a_junction_target_is_not`、`a_download_larger_than_256_mib_is_verified_and_proved`。
- 单文件程序在 YeZi 之外被删除、记录被盘点隐藏后重新安装：`e2e_single_file_reinstall_replaces_a_record_whose_program_was_deleted`（修复前报「无法登记安装意图……Query is not read-only」）。
- 卸载不写 `<data_dir>/quarantine/`、升级后不留 `.yezi-*` 槽位：便携 e2e 中的 `parked_slots` 断言，`kept_backups_from_earlier_versions_are_deleted_and_marked`。
- 跨盘卸载：卸载改为原地删除（`protected::Files::remove`），不再跨卷移动；自动化测试只覆盖同一临时卷，跨盘需真机 W3 验证。
- Linux RPM `-U` / `-e` 参数、ELF 私有库布局、macOS 同 Bundle ID 自更新：`rpm_native`、`elf_runtime`、`bundle` 用例。这些只能在 Linux / macOS 上运行，本机只做了 x86_64-unknown-linux-gnu 交叉 `check` / `clippy`。

## 真机冒烟清单（维护者执行）

以下各项尚未在真机执行。自动化测试不能代替这些步骤，请逐项勾选并记录应用、版本与结果。

- [ ] **W1 扫描导入应用更新**：导入一个已安装的 GitHub 开源桌面软件（如 T3 Code 或同类 Electron Setup EXE），一键更新，完成安装并启动。
- [ ] **W2 系统级 MSI 安装与卸载**：普通用户安装一个需要 UAC 的开源 MSI；静默失败时应自动打开安装向导或 UAC；安装后可启动，随后在 YeZi 内预览并卸载成功。
- [ ] **W3 便携 ZIP 跨盘**：在非 C 盘或自定义目录安装含多个 DLL 的便携应用（Electron / Qt），启动后让它写入同目录文件，原地升级后配置仍在、目录旁无 `.yezi-*` 残留；卸载后空间立即释放，数据目录下无 `quarantine/`。
- [ ] **W4 单文件 CLI**：安装或纳管一个单文件 `.exe`（如 jbgit / yt-dlp），终端启动、原地升级与卸载都不影响同目录其他文件。
- [ ] **W5 自更新后卸载**：已装应用在 YeZi 外部升级或改动文件后，在 YeZi 中仍能更新，或在确认后调用官方卸载程序。
- [ ] **M1 macOS**：`.dmg` / `.app` 安装、升级（含 Sparkle 自更新后的升级）与卸载；`.pkg` 安装后能记账。
- [ ] **L1 Linux**：`.deb`、AppImage、`.rpm` 的安装、更新与卸载（RPM 需要 `rpm` 与 `pkexec`，存在反向依赖时应显示 rpm 的拒绝原因）。

| 项 | 日期 | 环境 | 应用与版本 | 结果 |
| --- | --- | --- | --- | --- |
| W1 | | | | |
| W2 | | | | |
| W3 | | | | |
| W4 | | | | |
| W5 | | | | |
| M1 | | | | |
| L1 | | | | |
