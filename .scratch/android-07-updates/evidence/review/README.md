# Android 07 两轮复验

2027-01-01，Windows 10 x64，本地 `dev-android`。固定基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`，开发交付 `ccb00915d5cd0cc4eb564dcf5bf5474434541454`，最终测试对象 `920eea82344fbd2b12f377c72dae4f4113c98a05`。仅使用隔离目录、自有测试包、固定响应和调试身份。未推送、未发布、未使用真实账号。

[宿主测试节选](host.txt) · [浏览器对照](browser/README.md) · [构建与清单](build.txt) · [模拟器](emulator/README.md)

两轮分别执行 `git rev-parse <基线>`、`git diff --merge-base <基线>`、`git log <基线>..HEAD --oneline`、`git ls-files --others --exclude-standard`。首轮有 0a4b7c91、ccb00915，第二轮另含 dda4e0bf。两次均为 107 个文件，无未跟踪文件。每轮由新的 Standards、Spec 两个独立代理并行检查。第二轮修复后只验证。

## Standards

- 首轮 5 项规范问题、2 项判断，见 `dda4e0bf`。检查在读取设备能力前取得代次，慢包查询不能覆盖新关联预览。按 ADR-0019、0041，快照离线复核包映射、冻结和跳过规则。未确认数使用 CountBadge，限流单独提示，名称旁显示锁形图标。封闭状态改用枚举，映射改用具名字段。
- 第二轮 1 项规范问题、2 项判断，见 `920eea82`。取消关联后同一资产仍能按移动壳指南显式重下。未决版本区分等待和未知，已完成任务查找收口到注册表，跨异步边界重新读取。

## Spec

- 首轮 7 项，其中 6 项已处理。写入和同步后重新核对选择、来源与发布凭据，失效即放弃会话。待确认会话不掩盖外部变更，旧成功回执不能挡住确认移除或同签回退后的新下载。检查与关联预览防迟到，读屏可获取项目、版本和操作状态。
- 第二轮 4 项，其中 3 项已处理。包观察代次覆盖会话回写，即使两次会话状态都是 unknown，旧成功结果也不能倒写实际版本。取消关联后不复用原安装授权。移除后遇受限查询显示受限，恢复可见再核对。
- 两轮都记录 07-03 真机阻塞，无范围扩张。两轴分别计数，重复发现只修复一次。

## 调用路径与回归范围

Tauri 的 InstalledView 经 useMyAppsState、useUpdatesState 和 installer API 调用 commands.rs。GPUI 的 views/installed 经 stores/app_store/install.rs 和 library.rs 访问相同的 installer、updates 门面。二者共用 updates_check、updates_rules、installer_query 和 installer_uninstall。Android 经 apps/mobile 的 session/installs.rs 进入 yezi-core，复用 yezi-catalog 的有界发布请求、yezi-model 版本控制规则和 yezi-assets 的单包判断。Android 的安装、查询、启动和卸载由内置 Kotlin 读取系统事实或交给系统确认。桌面默认通道与发布入口未改。

## 宿主验证

Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Vitest 3.2.7，Python 3.13.0，OpenSSL 3.5.5。独立 APPDATA、LOCALAPPDATA、TEMP、TMP，宿主命令移除 ANDROID_HOME、JAVA_HOME 和对应 PATH，使用本地依赖缓存。工作区总计不重复计入专项。

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --offline --workspace --no-fail-fast` | 2,921 通过，0 失败，59 默认忽略。核心 426、架构守卫 29、移动壳 21、Tauri 库 35、GPUI 主程序 712。首轮工作区通过的用例名称全部保留 |
| `cargo test --locked --offline -p yezi-core --lib -- apk_download::updates:: updates_check:: updates_rules::` | 41 通过，含 Android 10、桌面检查 25、规则 6 |
| `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib -- session::installs apk_download::` | 核心 35、壳 6 通过。HTTPS 单独执行 |
| `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-model -p yezi-desktop --lib -- transfer:: github:: detail_fetch digest:: downloader_ installer::download::` | 290 通过、1 默认忽略由下一行单独补跑 |
| `python -B apps/mobile/tests/https_download.py`、`python -B scripts/test-offline-https-manual-archive.py`、`python -B scripts/test-release-corpus.py` | 回环 TLS 各通过 1 项，固定语料 4 项通过 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build` | 无 yezi-desktop、yezi-scanner、yezi-plugins、gpui、rfd、openssl-sys |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`、`cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 均通过，默认桌面特性 |
| `pnpm --dir apps/mobile check`、`pnpm --dir apps/tauri check` | 移动 128 通过，Tauri 2,592 通过。首次桌面检查未设跨仓夹具，2,591 通过、1 跳过 |
| `pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo`、移动 Vite 和五组离线渲染 | 桌面前端两轮未改，Demo 在交付版、桌面生产构建在首轮修复版通过。移动端最终截图与命令见[浏览器记录](browser/README.md) |

跨仓验证使用仓库外独立 YEZI_052_FIXTURE_DIR。将 tests/fixtures/split_release.json 包成单元素数组保存为 catalog.json。用同次工作区生成的测试程序，依次运行核心 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、Tauri `split_draft_keeps_the_same_release_repo_in_both_issue_paths` 和 GPUI `split_confirm_displayed_release --ignored`，各通过 1 项。保留环境变量重跑 Tauri 前端。两端输出的 Cumora 与 RustDesk 目标 JSON 分别相等，覆盖源码标识、有效发布仓、Release ID、标签、默认文件和全部资产凭据。确认模拟剪贴板内容与测试载荷相同。未打开真实提交页。

## 失败与限制

- 首轮在交付版上加入回归。首次新夹具持有 SQLite 锁时调用快照，结束该次测试进程并缩短夹具锁的生命周期。重跑 `cargo test --locked --offline -p yezi-core --lib -- apk_download::` 有 6 项预期失败。移动 `pnpm --dir apps/mobile exec vitest run tests/updates.test.tsx tests/installs.test.tsx` 有 3 项预期失败。修复中一次枚举初始化未改全，随后原取消升级测试暴露匹配目标的包观察提前更换了关联 ID。保留原断言，修复后核心 32、桥 6、移动前端 126、工作区 2,918 通过。
- 第二轮 `cargo test --locked --offline -p yezi-core --lib -- apk_download::tests::installation` 新增 3 项修前失败，均在最终源码通过。设备的旧 IPC 完成顺序断言和浏览器参数误传分别见对应记录，不作为通过项。
- 工作区默认忽略项中单独执行两项 HTTPS 和一项 GPUI 跨仓。其余 56 项未执行，涉及其他平台、本机环境、插件、手工与性能夹具等。Tauri 测试有 React act 提示，Demo 有分块体积提示。没有 Linux 或 macOS 宿主回归，未触发远程 CI。

## Android 产物和交接

按[移动壳指南](../../../../docs/guides/android-shell.md)在仓库外从对应提交导出副本，以 `pnpm install --offline --frozen-lockfile --ignore-scripts` 准备依赖。Tauri CLI 2.11.4、Tauri 2.13.0、OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、NDK 29.0.14206865、Build Tools 36.0.0。调试身份 com.yezi.mobile.debug 0.4.3 (4003)，最低 API 24、目标 36。

1. 在 apps/mobile 设置 `ORG_GRADLE_PROJECT_yeziInstall=true`，依次运行 `pnpm exec tauri android build --debug --apk --target x86_64` 与 `--target aarch64`。另设 false 构建 x86_64 浏览版。各自保存 APK，运行 `python tests/check_apk.py <apk> <x86_64 或 arm64-v8a>`（浏览版加 `--browse`）、`apksigner.bat verify --verbose <apk>`、`zipalign -c -P 16 4 <apk>`。三份原样包通过。安装版各 43 个具名查询，浏览版 0 个，无全量查询。原样 libyezi_mobile.so 均不含临时 PEM 证书、回环端口、样本包名或项目标记。两份受控回放包均包含这四项。
2. 在 src-tauri/gen/android 以 true、false 分别运行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，各 13 项通过。Gradle 与 Tauri 依赖存在弃用及原生访问提示。
3. 本机 adb 初始无设备。仅专用 API 36 x86_64 模拟器可用。ARM64 只构建、验签和静态核查。未跑真机、最低 API 24、API 25、厂商系统、签名轮换实机或 TalkBack 语音。未使用真实线上服务。

[08-01](../../../android-08-release/issues/01-candidate.md) 直接依赖 07-03。04-03、06-03、07-03 的真机路径仍需在获准隔离 ARM64 真机补测，覆盖离线、首次安装授权、拒绝与恢复、取消重试升级、启动、卸载、收藏及前台重核。最低系统与目标系统需分别验收。叶子调试壳之间使用相同版本码覆盖，不证明叶子候选自身递增版本码升级或正式签名可发布。本轮未生成发布候选，未进入 08。
