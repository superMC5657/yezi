# Android 01-05 · 固化架构检查与双桌面回归

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-04](04-link.md)

## 交付

把目标依赖检查和链接验证接入独立自动化。复跑本步命令，分别验证 Tauri 桥接和 GPUI 调用路径，对比 01 基线。

## 验收

- [x] 在测试样本中引入间接桌面依赖可触发检查失败。正常 Android 目标通过。
- [x] 两壳独立验证启动、搜索、扫描、下载取消、插件启停、退出和迟到事件，分别列出已跑及未跑平台。

## Comments

### 2027-01-01 · 本地回归通过

被测实现 `0b7ea0886469090a69fedce27d567bfc08868c9e`，包含核心 `9af29474`，对照 `aa283a8d`。Windows 10 x64 MSVC，rustc/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Android 工具链及干净链接详见 01-04。隔离路径同 01-01，桌面命令不使用 NDK 或 Android 环境变量。本机记录在 `Z:\rust_workplace\yezi-01-logs\`，前缀 post、verify、confirmed、recheck、quality、bun。

- `cargo test --locked -p yezi-core --test architecture_guards android_target` 两项通过。正常目标及带开发依赖的隔离目标均检查 Cargo 实际解析的包名。负例是独立临时工作区，Android dev-dependency 引入 helper，helper 的 build-dependency 把 yezi-plugins 改名为 alias。普通树通过，测试树准确识别禁用包。首版夹具把目标条件写在宿主构建依赖上，Cargo 没有选中该边，断言失败。将条件移到目标测试依赖后复验通过。独立自动化见 [android-core.yml](../../../.github/workflows/android-core.yml) 与 [验证脚本](../../../scripts/check-android-core.py)。
- `cargo run --locked -p yezi-core --example android_core_smoke -- Z:/rust_workplace/yezi-01-logs/smoke-host` 使用全新目录，输出 `startup 1: localsend/localsend` 并退出 0。只运行本地详情和收藏路径，未开启远端请求。
- `pnpm install --frozen-lockfile`、`pnpm check`、`pnpm build` 通过，198 文件、2591 通过、1 跳过。`cargo fmt --all -- --check` 与 `cargo clippy --locked --workspace --all-targets -- -D warnings` 通过。
- `cargo build --locked -p yezi-tauri`、`cargo build --locked -p yezi-gpui` 分别通过。移除基线检出后再构建 Tauri 时共享 Cargo 目录中的旧 build.rs 程序仍引用基线资源路径，报 os error 3。刷新本检出 build.rs 时间戳后重新编译成功，构建脚本内容未改。

| 默认命令 | 基线通过 | 当前通过 | 当前失败 | 默认忽略 |
| --- | ---: | ---: | ---: | ---: |
| `cargo test --locked -p yezi-core` | 393 | 398 | 0 | 7 |
| `cargo test --locked -p yezi-tauri` | 44 | 45 | 0 | 4 |
| `cargo test --locked -p yezi-gpui` | 715 | 716 | 0 | 11 |
| `cargo test --locked --workspace` | 2808 | 2815 | 0 | 58 |

**Tauri stable**　`desktop_ipc_keeps_startup_search_scan_cancellation_and_plugin_switches` 通过 mock WebView 调用真实 IPC，验证快照、LocalSend 搜索、临时便携目录扫描、拒绝旧尝试、取消当前下载、随附插件启停和关闭。`recovery_bridge_skips_covered_downloads_and_delivers_the_post_cut_retry`、`plugin_events_send_only_revision_and_recover_after_lag` 与 `issue34_tauri_mock_exit_defers_without_rejecting_the_accepted_write` 通过。

**GPUI preview**　`desktop_startup_restores_cancellable_download_and_searches_and_scans_offline` 经 AppStore 和 AppImportModal 验证启动、取消、搜索、扫描和退出。新增用例首次失败为扫描结果 0 行，离线夹具覆盖了受信来源。保留原 source_url 并仅去除远程图标后整包通过。`the_switch_installs_a_bundled_plugin_and_opens_its_settings` 验证关闭保留设置，`lagged_core_event_pump_preserves_terminal_downloads_in_app_store`、`actual_quota_store_recovers_a_missed_logout_without_reviving_startup` 和 `issue34_gpui_quit_drains_fifo_and_the_actual_window_sample` 通过。

**真实插件宿主补测**　Bun 1.5.0 的可执行文件摘要匹配 config/yezi.toml。设置 YEZI_TEST_BUN_EXE 和隔离 YEZI_TEST_PACKAGES，后者含 a.zip、b.zip，使用 tests/fixtures/plugins/valid.json 派生的 fixture.a、fixture.b 和固定本地动态选项，不访问外网。分别对上述两壳测试程序执行 `fixed_plugin_packages --ignored --nocapture`。Tauri 两包复用 PID 30612，GPUI 两包复用 PID 28048，均在移除和退出后确认宿主停止。核心测试程序执行 `services::plugins::tests::managed:: --ignored --test-threads=1`，运行中 401、目录选择与快照三项通过。五项补测不重复计入表格。

**未执行**　Linux 和 macOS 无对应本机环境。本地提交未推送，未触发远端 CI，无本提交的其他平台 CI 结果。其余默认忽略的发行、签名、外部夹具及性能场景未作为本步验收运行。没有产品 UI 改动，两个壳的运行证据为桥接与 headless 测试，未进行设备运行或手机 UI 验收。

移除基线工作树后的独立复验记录在 `recheck.txt`。Tauri 构建、Tauri 测试与工作区测试均退出 0，计数与上表一致。
