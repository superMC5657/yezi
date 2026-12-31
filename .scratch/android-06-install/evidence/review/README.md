# Android 06 · 两轮复验

2027-01-01，`dev-android`。固定基线 `7ac3a03e6217cb4f107684a07ef9a386f1e21aa1`，开发交付 `792a2d8635c16e79c96531b83955c52b16336af4`，第一轮修复 `a12d72365cdd9be46bea6b77618a408c0e609bc8`，最终被测源码 `ef23c43e6a06a920ac29239ffb53943d1f11b27b`。仅验证安装阶段。见[宿主日志节选](host.txt)、[构建检查](build.txt)和[模拟器验收](emulator/README.md)。

## 入口与审查

Tauri 注册表 `commands::install_app` 经 `apps/tauri/src-tauri/src/commands.rs`，GPUI 经 `apps/gpui/src/stores/app_store/install/queue.rs`，都调用核心 `InstallerFacade::install_app_attempt`，由 `installer_install.rs` 绑定尝试并进入桌面引擎。移动端 `install_apk` 调用 `CoreRuntime::start_apk_install`，沿用 05 的 `recheck_apk`，核心复核发布、包身份、设备与文件，按包名互斥。Kotlin 在写入系统会话的同一条流上核对长度与 SHA-256。系统成功回执与同包名、版本、签名的设备事实同时成立才计入安装记录。

两轮分别执行 `git rev-parse <基线>`、`git diff --merge-base <基线>`、`git log <基线>..HEAD --oneline`、`git ls-files --others --exclude-standard`。第一次 98 文件，提交 21c12e4b、792a2d86。第二次 99 文件，另含 a12d7236。均无未跟踪文件，分别由全新 Standards 和 Spec 代理并行审查。第二轮修复后只验证。

| 轮次 | Standards | Spec |
| --- | --- | --- |
| 1 | 3 项规范问题为文件变化后旧核验仍显示、离开文档仍监听授权和私有数据目录。2 项判断为过早显示提交和重复错误映射。均已处理 | 旧 API 不能证明提交、设置后台超时后漏查、实际版本与发布标签混用且长码丢失，均已处理。真机受阻 |
| 2 | 2 项规范问题为有效回调丢失和关闭弹窗后拒绝无提示。1 项判断为重复的等待回执状态枚举。均已处理 | 回调与提交返回交错、下载任务经详情打开时缺应用名均已处理。真机仍受阻 |

回归先在待修源码上执行 `cargo test --locked --offline -p yezi-core --lib apk_download::tests::installation` 和 `pnpm --dir apps/mobile exec vitest run tests/installs.test.tsx`。首轮核心 6 项在同一写入前状态断言上失败，移动 5 项失败。第二轮移动 3 项失败。第一轮修后 `cargo test --locked --offline -p yezi-core --lib apk_` 27 通过、1 默认忽略，`cargo test --locked --offline -p yezi-mobile --lib` 19 通过，移动 99、Kotlin 8 通过。最终结果如下。

## 工具链与隔离

Windows 10.0.19045 x64，Rust/Cargo 1.101.0，Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Vite 6.4.3、Tauri CLI 2.11.4，Python 3.13.0、Playwright 1.56.0、Chromium 141.0.7390.37，OpenJDK 24.0.2、Gradle 8.14.3、Kotlin 2.3.10、Android SDK 36、Build Tools 36.0.0、NDK 29.0.14206865、adb 37.0.0。宿主测试为独立 APPDATA、LOCALAPPDATA、TEMP 和 TMP，下载测试在回环 TLS 上运行。桌面未执行真实安装或对外提交。

## 移动界面

`pnpm --dir apps/mobile check` 类型检查、5 文件 103 项通过，含安装 27 项。根目录设置仓库外独立 DEMO_OUT_DIR、MOBILE_OUT_DIR 后运行下列命令。浏览器全程拦截请求，桌面只打开 Tauri Demo 的安装弹窗，移动端使用固定 IPC。四组通过，分别保存输出。Demo 有分块大小提示。

```powershell
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR <06输出> --installs
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR <05输出> --downloads
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR <04输出> --apk
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR <03输出>
```

- 逐图对照 [Tauri 浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)，手机 [390×844 确认](browser/mobile-confirm.png)与[未校验风险](browser/mobile-risk.png)保留灰阶背景、圆角面板、键值信息和主次按钮。未勾风险时主操作禁用。[844×390 横屏](browser/mobile-landscape.png)固定操作区，[320×568 字号 140%](browser/mobile-large.png)正文可滚动，长文件名能折行。检查可见按钮至少 44×44 CSS px 和横向溢出。
- [授权说明](browser/mobile-permission.png)、[取消后重试](browser/mobile-cancelled.png)需要用户再次确认。关闭弹窗后[迟到的设备错误](browser/mobile-late.png)只出现一次。初测通知遮挡安装按钮，调整到无底栏页面的底部后重新渲染，图中按钮完整可见。
- [待确认](browser/mobile-unknown.png)仅可重新查询，核对后才出现[成功](browser/mobile-installed.png)与[我的应用](browser/mobile-mine.png)的实际 2.0 #42。跨阶段复测[我的](browser/03-mine.png)、[离线更换同名候选](browser/04-offline-replaced.png)、[摘要匹配但包名错误](browser/05-identity.png)、[下载长列表返回](browser/05-list-return.png)。浏览器证据仅说明界面行为。

## 最终宿主与双桌面

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --offline --workspace --no-fail-fast` | 2,899 通过，0 失败，59 默认忽略。含核心 406、架构守卫 29、移动壳 19、Tauri 库 35、GPUI 主程序 712 |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`、`cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 均通过。两个桌面壳保留默认能力 |
| `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-model -p yezi-desktop --lib -- transfer:: github::detail_fetch digest:: downloader_ installer::download::` | 64 通过，1 默认忽略在下一行补跑 |
| `python apps/mobile/tests/https_download.py`、`python scripts/test-offline-https-manual-archive.py` | 各补跑 1 项通过。实际回环 TLS 覆盖上游无摘要、校验不符、错包、同长度变动、发布变化、取消与重试 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build`、`python -B scripts/test-release-corpus.py` | 依赖树未见 yezi-desktop、yezi-plugins、yezi-scanner、gpui、rfd、openssl-sys。发布语料 4 项通过 |

首次 `pnpm --dir apps/tauri check` 在未加载跨仓夹具时 2,591 通过、1 跳过。补齐下述夹具后重跑，类型检查和 198 文件 2,592 项全部通过。`pnpm --dir apps/tauri build --outDir <仓库外目录>` 通过。

桌面跨仓夹具使用独立 `YEZI_052_FIXTURE_DIR`。把 `tests/fixtures/split_release.json` 包成单元素数组保存到该目录 catalog.json，依次在工作区测试二进制运行 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、`split_draft_keeps_the_same_release_repo_in_both_issue_paths`、`split_confirm_displayed_release --ignored`，各通过 1 项。含此项共补跑 3 个工作区默认忽略用例，不重复累计。其余 56 项涉及专属平台、桌面程序或插件夹具、性能与本机数据等，未执行。

## Android 构建与核验

在 `apps/mobile` 串行执行 `pnpm exec tauri android build --debug --apk --target x86_64` 与 `--target aarch64`。浏览版另设 `ORG_GRADLE_PROJECT_yeziInstall=false`，安装版为 true。原样工程使用默认 Cargo 目录，回放副本独立指定 CARGO_TARGET_DIR。回放仅在仓库外追加自有测试包种子与进程内回环 HTTPS 配置。实际设备使用范围见[模拟器记录](emulator/README.md)。

每包均执行 `python tests/check_apk.py <apk> <ABI>`（浏览版追加 `--browse`）、`apksigner.bat verify --verbose <apk>`、`zipalign -c -P 16 4 <apk>`、`aapt2 dump permissions <apk>`。各包 v2 签名和 16 KiB 对齐通过。按 SHA-256 确认 02 对照包 C9330560…0076B，和 06 浏览版权限逐行相同。原样安装版增加 REQUEST_INSTALL_PACKAGES、43 个有限可见包名和 1 个私有系统接收器。回放版另有自有测试包。无全部包查询、共享存储或叶子插件。ARM64 仅构建与静态检查。

在 `apps/mobile/src-tauri/gen/android` 执行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，9 项通过。JDK 24 以 universalDebug、universalDebugUnitTest 编译输出及 Kotlin stdlib、JUnit 4.13.2、Hamcrest 1.3 为 classpath，循环直接调用 `InstallTransferTest.callbacksAndCommitReturnSerializeAcrossInboxInstances()` 100 次，全部通过。覆盖两个独立回执句柄、确认与成功回调、提交返回在前或在后、重复回调。此为 JVM 交错测试。系统页和进程回收另有设备证据。

### 异常处理

- 同一 PowerShell 进程运行多个构建，最初两份 x86_64 对照产物继承了回放目标目录。解压原生库检查发现临时 CA、127.0.0.1:18706、样本包名与项目 ID，废弃散列 65833569…ff4f1、1bdb6880…8fd0c，未装入模拟器。清除对照进程的 CARGO_TARGET_DIR 并重新构建。逐一检查 `libyezi_mobile.so`，三份原样产物这四类特征均不存在，只有回放版包含它们。最终散列见[构建回执](build.txt)。
- 串行包装脚本留在 apps/mobile，首次跳转 Gradle 目录时路径重复。回仓库根目录后重跑成功。JDK 原生访问、生成的 WebView 代码与 Gradle 弃用提示仍有输出。

## 设备结论及交接

Android 16 x86_64 上，系统确认、拒绝、取消、同包互斥、同长度替换、授权撤回、异签冲突、回收恢复和查询受限见[设备证据](emulator/README.md)。目视检查[浅色横屏](emulator/final-landscape.png)和[深色竖屏](emulator/journey-confirm.png)，授权返回后主操作按风险确认状态禁用，系统操作区与键值信息分离。实测[主区与触控高度](emulator/viewport.txt)没有横向溢出，按钮至少 44 CSS px。系统安装对话框由 Android 提供。

真机项受阻。本次只允许操作隔离模拟器，未连接专用 ARM64 真机。API 24–25 系统交互、TalkBack 语音、物理满盘、企业策略、开发者验证拒绝没有设备证据。旧版会话中断与失败分类使用 JVM 固定输入。正式签名、外部提交、发布、推送及 07 均未执行。真机交接按 [06-03](../../issues/03-reconcile.md) 复测并单独记录设备和结果。
