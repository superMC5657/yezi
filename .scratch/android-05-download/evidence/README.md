# Android 05 · 前台下载与核验验收

2027-01-01，dev-android。基线 `52080d1a1e2ff0f60964f26fc5740155b803fe36`，被测源码 `6c59317baec37ad1ee71d5abec4f4c49b3748b85`。本目录只有测试记录和实图。调试包、临时数据与构建日志不入库。

## 工具链和边界

Windows 10.0.19045 x64 MSVC，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，TypeScript 5.9.3，Vitest 3.2.7，Vite 6.4.3，Tauri CLI 2.11.4 / Rust 2.13.0，OpenJDK 24.0.2，Gradle 8.14.3，Kotlin 2.3.10，Build Tools 36.0.0，NDK 29.0.14206865，adb 37.0.0，Python 3.13.0。步骤参照[移动构建指南](../../../docs/guides/android-shell.md)。

Tauri 从 `commands::download_asset`，GPUI 从 `stores/app_store/install.rs` 进入 `InstallerFacade::download_bound`。两端经 `services/installer_download.rs`、桌面 `DownloadSession` 复用 `yezi_net::transfer`。桌面安装锁、缓存、文件发布与安装执行留在原层。移动入口只调用 yezi-core，04 的设备、原始发布仓、完整资产与可信包名依据共同参与选择指纹。新增摘要依据区分上游没有提供、取得失败和声明冲突。旧缓存只有空摘要时须先刷新。

## 自动化

宿主 Rust 工作区回归使用新的 APPDATA、LOCALAPPDATA、TEMP、TMP 和隔离配置，移除 Android/JDK 环境。仅使用临时 SQLite、测试文件与固定响应。Corepack 在隔离工具目录初始化 pnpm。业务交互没有对外提交、发布或推送。

| 命令或测试对象 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`、`cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 通过，保留两个壳的默认能力 |
| `cargo test --locked --offline --workspace --no-fail-fast` | 2,883 通过，0 失败，59 默认忽略。含 29 项架构守卫、395 项核心单测、15 项移动壳、712 项 GPUI 主程序、35 项 Tauri 库测试。另行执行的忽略项单列 |
| `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-model -p yezi-desktop --lib -- transfer:: github::detail_fetch digest:: downloader_ installer::download::` | 64 通过，1 项 HTTPS 单跑。直连、镜像、重定向、无长度、截断、过长、206、摘要错误、真实只读写失败、末块取消重试和校验清单回放。覆盖 API、逐文件清单、聚合重复声明以及无法读取 |
| `python scripts/test-offline-https-manual-archive.py`、`python apps/mobile/tests/https_download.py` | 分别 1 通过。Git 自带 OpenSSL 3.5.5、临时证书与回环镜像。后者发起 6 次受控请求，依次覆盖实测不符、摘要通过但包名错误、没有官方摘要、检查途中换文件、检查途中换 Release、匹配成功。重开再验证凭据变化和同长度文件替换 |
| 工作区内 `services::apk_download::tests`、`apk_inspection::tests`、`session::downloads::tests` | 4 + 3 + 1 通过。包含过期、换仓、缺少依据、非法字段、已用尝试重放、旧进度、半成品、签名信息与设备要求。空间不足用 StorageFull 注入、任务落库失败用真实只读 SQLite，未填满物理磁盘 |
| `pnpm --dir apps/mobile check`、`pnpm --dir apps/tauri check` | 移动 68 通过，含 18 个下载视图测试。Tauri 常规 2,591 通过、1 条件跳过。补齐夹具后 198 文件 2,592 全过。React 有既有 act 提示 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build` | 无 yezi-desktop、yezi-plugins、yezi-scanner、gpui、rfd、openssl-sys |

桌面验证包含核心实际受控传输、安装路径与取消，Tauri 的 `download_snapshot_ipc_serializes_latest_typed_frame_flat_and_per_attempt`、`installer_failure_ipc_preserves_cancellation_stage_and_real_failures`、`recovery_bridge_skips_covered_downloads_and_delivers_the_post_cut_retry`，GPUI 的 `desktop_startup_restores_cancellable_download_and_searches_and_scans_offline`、`header_timeout_feedback_in_both_command_paths_yields_to_a_fresh_download`、`integrity_failure_beats_late_cancel_and_ordinary_error_at_the_real_callback`。另在临时 YEZI_052_FIXTURE_DIR 放入单项数组形式的 tests/fixtures/split_release.json，依次调用工作区测试二进制的 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、`split_draft_keeps_the_same_release_repo_in_both_issue_paths`、`split_confirm_displayed_release --ignored`，再用同一目录跑 Tauri 前端。仅使用模拟提交、剪贴板和测试回执。

## 实际渲染

设置独立 DEMO_OUT_DIR、MOBILE_OUT_DIR，执行 `pnpm --dir apps/tauri build:demo`、`pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR` 和 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-05-download/evidence/browser --downloads`。Playwright 1.56 / Chromium 141.0.7390.37，仅本地静态资源与固定 IPC。另回放 03 与 04（无参数和 --apk）。Demo 有分块警告。

- 目视对照 Tauri 1280×860 应用内仅下载[浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)，手机 390×844 [开始](browser/mobile-start.png)、[进度](browser/mobile-progress.png)、[取消后重建](browser/mobile-cancelled.png)、[核验详情](browser/mobile-verified.png)、[未校验](browser/mobile-unverified.png)、[包名不符](browser/mobile-identity.png)。中性画布、标题字重、辅助文字、图标与进度条协调，手机任务操作独立成行，触控目标至少 44 CSS px。
- 844×390 [未知长度](browser/mobile-landscape.png)与[摘要不符](browser/mobile-mismatch.png)，320×568 [140% 字号](browser/mobile-large.png)下证书换行，无横向溢出。浏览器回放只验证交互，进程、文件与包事实见下方。

## Android 调试包与实测环境

在 apps/mobile 串行执行 `pnpm exec tauri android build --debug --apk --target x86_64` 与 aarch64，按 ABI 保存。两包均通过 `python tests/check_apk.py <apk> <ABI>`、`apksigner verify --verbose` 和 `zipalign -c -P 16 4`，各含单一 ABI、6,394 个 DEX 类和 12 个本地命令。权限只有网络、网络状态与包内签名接收器，无安装权限。Gradle 有弃用提示，JDK 有原生访问提示。

| 0.4.3 调试包 | SHA-256 |
| --- | --- |
| x86_64 未注入测试证书，安装及恢复通过 | `8d02de9ae7bc7b56fd96a12b49cb892727cb41dae35f7d2f1f23a3506ddba33d` |
| arm64-v8a 仅构建与静态检查 | `5625e418a368cf9cea91efb765cec294d5f4ae54ac01e0dbc21ee2977998329e` |
| x86_64 独立 HTTPS 回放副本 | `1ac08d1789576eade3656ce30fb00228dbc0af156f627ac9588940593046893e` |
| 独立归档读取测试程序 | `c548d5c8fa86550535bf7c4406f08de98301a24bde109106d7350e8f5e88d393` |

沿用 [04 模拟器](../../android-04-assets/evidence/review/README.md)，Emulator 36.4.9.0，Android 16 API 36 x86_64，1080×2400、420 dpi，WebView 133.0.6943.137。`-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。确认飞行模式、Wi-Fi 关闭、旧测试包 4e9f3cee…f699、仅一条 LocalSend 固定详情和空收藏。操作限定 emulator-5578 的一次性覆盖层。

### 自有归档

执行 `python apps/mobile/tests/apk_samples.py <新目录> --package org.localsend.localsend_app --mib 4 --classes <universalDebug Kotlin 输出>`，用本地 aapt2、NDK、临时签名构造固定归档。只安装 reader-test.apk 并运行 `adb shell am instrument -w org.yezi.readertest/.ReaderTest`。[10 项通过](emulator/reader.txt)，含加载 WebView 后读取无原生库、ARM64 原生库、错包名、独立 split、需要分包的 base、高最低 API、未签名、截断、伪装和越界标识。ReaderTest 的证书指纹为 70489d…b254。下载链使用同一生成方式的另一批 plain.apk，4,202,898 字节，SHA-256 为 `6d30c7473e2a9f69dad130e54c43ed20cef327652c727c604c501f12e512cae7`，证书指纹为 5fc33e…1835。包名用于匹配内置种子，样本与真实上游发行包无关。

### 受控 HTTPS 与操作顺序

在仓库外单独构建回放副本，比对本次变更的 crates 和 apps/mobile 源文件，唯一差异为 client_registry.rs 的客户端构造。副本在进程内为 API、原始资产与测试镜像添加回环解析及临时 CA。用 `adb reverse tcp:18705 tcp:18705` 连接 127.0.0.1 上的 Python TLS 服务，未修改系统证书和 hosts，未关闭 TLS 核验。[实际请求](emulator/https.txt)里的域名是固定响应服务接收的 Host。Release 使用本地 v99、ID 733、RA_123、文件名 LocalSend-universal.apk，slow 每 320 ms 提供 64 KiB，mismatch 只改首字节，absent 省略摘要，conflict 与 unavailable 的同名 .sha256 分别返回 64 个 f 和 404。飞行模式下由调试 WebView 调用真实 browse_detail refresh 和校验命令，主路径使用 adb input 触控。未注入证书包另测恢复与离线失败。

[快照和 IPC 拒绝记录](emulator/snapshots.txt) · [PID、尝试、字节与文件](emulator/lifecycle.txt)。快照在截屏后另读，传输中的字节数可继续增加。

1. 拒绝外层路径、内层 URL、把 URL 当应用标识和旧选择。搜索 LocalSend 进入[详情](emulator/start.png)，点下载，看到[进度](emulator/progress.png)，[取消](emulator/cancelled.png)后目录为空。重试后通过系统返回进入我的与[下载任务](emulator/task.png)，对应目录只有 transfer.part。
2. Home 后 `adb shell am kill com.yezi.mobile.debug`，确认进程消失再冷开。PID 3640 → 3929，同一次尝试[已中断](emulator/interrupted.png)，无文件且无自动重试。手动重试得到[摘要不符](emulator/mismatch.png)，再次确认私有目录为空。
3. 再次重试，横屏[720,896 字节快照](emulator/landscape.png)，Home 再[热返回](emulator/background.png)为 2,097,152 字节，尝试 78e4…93c1 保持。转回竖屏展开[核验详情](emulator/verified.png)，版本 2.5.0 #25、最低 API 24、无原生库、包名精确一致。run-as sha256sum 与实测一致。再次回收后 PID 4205 [恢复成功](emulator/restored.png)。
4. 按固定响应分别重新刷新和发起，实测[未校验](emulator/unverified.png)、[摘要冲突](emulator/conflict.png)、[清单无法取得](emulator/unavailable.png)。后两次只请求清单，没有请求 APK。没有向安装器提交任何文件。
5. 再下载正确样本，停止进程并撤销反向转发。换回未修改的 x86_64 包，PID 4468 冷开[恢复归档](emulator/production.png)。仅在隔离副本把完成文件的首字节改为零，保留长度，PID 4624 重启[判定文件变化](emulator/changed.png)并清理。[断网重试](emulator/offline.png)失败后目录为空。深色[任务页](emulator/dark.png)、[说明浮层](emulator/info.png)、[系统返回](emulator/back.png)依次验证。第二次返回回到我的。确认样本包未安装，转发为空，模拟器和 HTTPS 服务已关闭。

## 排障和未验证项

- 首次并行编译时 checksum/apk.rs 尚未写入，另有 wait_cancelled 可见性错误，完成模块与导出后通过。移动轮询测试首次把数次计时放在同一 act 中，分开提交状态后通过。
- 首次临时副本缺少 Tauri 自动生成的 Activity，补齐同工具链生成文件。副本位于仓库内时被资源唯一性守卫查出，移至仓库外。移动临时目录时 PowerShell 遍历了依赖链接，已用 `pnpm install --offline --frozen-lockfile` 从缓存恢复 227 个依赖，锁文件未变。最终回放副本独立安装依赖。完整回归通过。
- 独立读取器首次未加载 WebView，叶子内核验读到了 com.android.webview 的清单并拒绝样本。改为唯一资源名读取候选的编译清单，测试程序也先加载 WebView。临时签名变化使测试程序覆盖安装失败，核对旧包摘要后只卸载本轮生成的测试程序并全新装入复测。最终调试包未包含诊断日志或测试 CA。
- `adb devices -l` 开始和结束时均无设备，缺少隔离 ARM64 真机。没有运行 API 24 设备、物理满盘、TalkBack 语音、macOS/Linux 原生桌面、真实上游下载、真实项目提交、候选安装、正式签名或发布。签名兼容与系统安装结果未判定。下一步使用尝试标识在核心复核来源和文件，未校验文件仍需独立确认。
