# Android 08-02 · Windows 双桌面回归

2027-01-01，本地 `dev-android`，被测桌面及共享核心提交 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8`。对照 [01 复审](../../android-01-core/issues/05-regression.md) 与 [07 宿主验收](../../android-07-updates/evidence/review/README.md)。Android 构建配置和验收脚本并行开发，未参与双壳构建。

Windows 10 19045 x64，rustc 1.101.0 (4fe83d837)，Cargo 1.101.0 (6b5fa4792)，`x86_64-pc-windows-msvc`，Node 24.14.0、pnpm 10.33.0、Python 3.13.0、OpenSSL 3.5.5。本机日志根 `C:\yezi-08-desktop-474ae06e`。独立进程将 APPDATA、LOCALAPPDATA、TEMP/TMP 分别指向其 roaming、local、tmp，保留本地 Cargo 与 pnpm 缓存。移除 Android SDK/NDK 变量、JAVA_HOME、Android 工具 PATH 项及 YEZI_GPUI_CHANNEL。设置 CARGO_NET_OFFLINE=true、CARGO_BUILD_JOBS=6、RUST_TEST_THREADS=6，使用默认桌面特性。

## 构建和回归

| 仓库根命令 | 通过 | 失败 | 默认忽略或跳过 |
| --- | ---: | ---: | ---: |
| `pnpm check`，198 个测试文件 | 2591 | 0 | 1 |
| `cargo test --locked -p yezi-core`，含 29 项架构守卫 | 461 | 0 | 8 |
| `cargo test --locked -p yezi-tauri` | 45 | 0 | 4 |
| `cargo test --locked -p yezi-gpui` | 716 | 0 | 11 |
| `cargo test --locked --workspace` | 2921 | 0 | 59 |

- `pnpm install --frozen-lockfile --offline`、`pnpm build`、`cargo build --locked -p yezi-tauri` 和 `cargo build --locked -p yezi-gpui` 分别通过。`DEMO_OUT_DIR` 指向日志根的 demo，`pnpm --dir apps/tauri build:demo` 通过，Vite 提示 tauri-mock 分块 525.03 kB。
- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings` 均通过。`cargo test --locked -p yezi-net --lib proxy::` 22 项通过。`cargo run --locked -p yezi-core --example android_core_smoke -- C:\yezi-08-desktop-474ae06e\smoke` 离线验证启动快照、搜索、缓存详情、收藏、事件和关闭，输出 `startup 1: localsend/localsend`。
- 按名称及出现次数对比 01 复审 `Z:\rust_workplace\yezi-01-review-ce576f5c\r2-workspace.log` 与本次 `test-locked-workspace.log` 的 `test … ... ok`，2819 个通过项全部保留，新增 102 个，汇总与 07 一致。架构守卫中 Android 目标隔离和改名间接构建依赖负例均通过。

两端均从 `CoreRuntime::prepare → bootstrap_prepared` 启动。[Tauri run](../../../apps/tauri/src-tauri/src/lib.rs) 经 [commands](../../../apps/tauri/src-tauri/src/commands.rs)，[GPUI main](../../../apps/gpui/src/main.rs) 经 [AppStore](../../../apps/gpui/src/stores/app_store/catalog.rs)，搜索共同走 [CatalogFacade::search_apps](../../../crates/yezi-core/src/services/facades.rs)。`cargo tree --locked -p <壳> --depth 1 -e normal` 核对两壳直接业务依赖均为 yezi-core。

- Tauri mock WebView 真实 IPC 的 `desktop_ipc_keeps_startup_search_scan_cancellation_and_plugin_switches` 通过，覆盖启动、LocalSend 搜索、临时目录扫描、拒绝旧尝试、取消当前下载和插件开关。事件桥覆盖 `recovery_bridge_skips_covered_downloads_and_delivers_the_post_cut_retry`、`plugin_events_send_only_revision_and_recover_after_lag`，退出覆盖 `issue34_tauri_mock_exit_defers_without_rejecting_the_accepted_write`。
- GPUI AppStore 和 AppImportModal 的 `desktop_startup_restores_cancellable_download_and_searches_and_scans_offline` 通过，覆盖恢复下载、取消、离线搜索与扫描。`the_switch_installs_a_bundled_plugin_and_opens_its_settings`、`lagged_core_event_pump_preserves_terminal_downloads_in_app_store`、`actual_quota_store_recovers_a_missed_logout_without_reviving_startup` 与 `issue34_gpui_quit_drains_fifo_and_the_actual_window_sample` 均通过。

## 隔离补测

以下补测单列，不叠加到工作区默认通过总数。测试程序取自各自 `cargo test` 日志中的 `Running unittests` 路径。

- `python -B apps/mobile/tests/https_download.py` 和 `python -B scripts/test-offline-https-manual-archive.py` 各通过 1 项。临时证书与 127.0.0.1 固定响应，分别验证 7 次和 4 次 GET。`python -B scripts/test-release-corpus.py` 4 项通过。
- 使用摘要符合 config/yezi.toml 的 Bun 1.5.0 (`YEZI_TEST_BUN_EXE`) 和从 01 复审复制的无网络回显包 fixture.a、fixture.b (`YEZI_TEST_PACKAGES` 指向日志根的 plugins)。两壳 `fixed_plugin_packages --ignored --nocapture --test-threads=1` 各 1 项通过，两个包在 Tauri 复用进程 41996，在 GPUI 复用 36968。核心 `services::plugins::tests::managed:: --ignored --nocapture --test-threads=1` 3 项通过，覆盖运行中 401、目录选择与快照。
- GPUI 设置 `YEZI_FRAME_TRACE=1` 运行 `stores::tests::runtime_scenarios:: --ignored --test-threads=1 --nocapture`，3 项通过。S2 保留两任务全部 256 条有序进度和模拟输入，4 次批处理、4 次资源通知。仅为桌面 headless 场景。
- `YEZI_052_FIXTURE_DIR` 指向日志根的 split，将 `tests/fixtures/split_release.json` 放入单元素数组写为 catalog.json。核心 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、Tauri `split_draft_keeps_the_same_release_repo_in_both_issue_paths` 各 1 项通过。带夹具复跑 `pnpm check` 为 2592/2592，模拟剪贴板与 IPC 载荷逐字节一致，无真实提交。首次经 PowerShell 函数调用 GPUI 补测时实际跑了默认集，目标 JSON 缺失，比较失败。直接执行 GPUI 测试程序 `split_confirm_displayed_release --ignored` 通过 1 项，再比对 Cumora v0.21.1 和 RustDesk 1.5.5 两份完整目标 JSON，双壳分别一致。

## 发布入口与边界

- `node --test scripts/release-ci.test.mjs scripts/bump-version.test.mjs scripts/build-latest-json.test.mjs` 16 项通过，Git 与 GitHub 操作只在内存模拟，版本和清单写入临时夹具。`python -B .github/scripts/test_ci_plan.py` 7 项通过。对照 `aa283a8d..474ae06e`，两份 release 工作流、scripts/release*、scripts/build-latest*、config/yezi.toml、tauri.conf.json、apps/gpui/build.rs 与 xtask 的 `git diff --exit-code` 退出 0。
- [Tauri](../../../.github/workflows/release-tauri.yml) 的标签为 `v*`，稳定版 `com.yezi.app` 保留 tauri-plugin-updater 2.14.1 和 `latest.json`、`latest-cn.json`。[GPUI](../../../.github/workflows/release-gpui.yml) 的标签为 `gpui-v*`，预览版 `com.yezi.app.preview` 使用 `gpui-preview-latest` 的 `latest-preview.json`、`latest-preview-cn.json`。Windows 默认构建产物 VersionInfo 分别为 YeZi 0.4.3 和 YeZi Preview 0.4.3。按 xtask 通道标记扫描 yezi-gpui.exe，`YEZI_GPUI_BUILD_CHANNEL=preview` 1 处、stable 0 处。工作区通道检查 `stable_channel_reuses_tauri_data_dir_and_stable_manifests_while_preview_stays_isolated`、`gpui_shell_defaults_to_preview_channel_while_core_stays_stable`、`gpui_release_workflow_only_publishes_preview`、`verify_binary_channel_enforces_compile_time_marker_parity` 及 `latest_json_matches_baseline_node_schema_and_channel_filenames` 均通过。
- Tauri 前端仍有 React act 提示。GPUI headless 日志中有 `Embedded resource not found: icons/brand/yezi-sprout.svg`，01 复审同样出现。实际 `YeziAssets` 的 `brand_sprout_serves_channel_svg_at_its_logical_path` 和 `svg_renderer_rasterizes_every_embedded_svg_without_error` 两项通过。未启动桌面产品窗口做人工目视检查。
- 工作区 59 个默认忽略项中单独补跑 11 个，其余 48 个未跑，涉及本机真实应用、独占窗口与剪贴板、插件专项、桌面安装器和其他平台夹具等。Linux、macOS 无本机执行环境，本地提交没有远程 CI 结果。未进行桌面签名打包、真实升级、上传、推送、打标签或发布。
