# Android 09A 两轮复验

2027-01-01，Windows x64，dev-android。固定基线 `4e49d3cdb2792dacbb3608b300fb54d52fd52069`，最终产品 `e460bafd878a9cddea80ccf40b2b6becbcef2421`。仅限 09A。本机调试包通过本轮宿主及模拟器矩阵。[08 发布限制](../../../android-08-release/evidence/decision.md)仍有效。

[测试节选](tests.txt) · [设备观测与调用](observations.txt) · [安装版检查](install.txt) · [浏览版检查](browse.txt) · [同数据前后图](visual.md) · [设备截图](device.md)

本轮文件根目录为 `C:/Y09AR`。早期开发记录中的 `C:/Yezi09A` 在复验中途已不可用，原因未确认。此前核验了原记录 325 条链接、227 张 PNG 和 APK 摘要。09.apk、自有样本、测试用签名和文档工具在本轮目录留有副本。原开发证据保留。本轮另从两个提交导出源码构建前端、重拍对照，并从最终产品打包。下列 PNG 仅在本地工作树可见，未加入 Git。

## Standards

- 第一轮 `eea49e6b`，4 项。高，授权设置往返跨预览沿用，违反 ADR-0045 授权和迟到规则。中，搜索回退未恢复分页前缀，违反 ADR-0040 返回规则。中，已核验任务缺少支持探测错误与重试，违反 ADR-0040 的决策位置要求。低，判断项 Duplicated Code，安装和来源测试重复构造路径。`f1b04542` 限定往返有效期并校验代次，返回读取完成后再取新预览，恢复分页与滚动，提供安装支持重试，共用 sandbox。
- 第二轮 `f1b04542`，3 项。中，详情无候选且无任务时关联动作的查询错误仍不可见。中，旧文档写命令的迟到回执能覆盖恢复后的读取失败。低，判断项 Duplicated Code，保留授权和保存失败时各自实现回滚。`e460bafd` 将错误放到详情动作旁，将下载和安装回执绑定到发起命令时的文档监听器，过期只通知重读。回滚共用同一函数，包含保留结果不明的最后一个文档。对应 ADR-0040 第 29 行及 ADR-0045 第 27 行。

## Spec

- 第一轮 4 项，均为中等。`f1b04542` 修正 01 的授权返回过期、API 24–25 缺值或异常值被当成拒绝、安装能力失败无本地重试，以及 02 搜索返回后只读第一页。Android 7 只接受明确的 0 和 1。旧读被恢复后的读取代，已完成的授权回查不可再次使用。
- 第二轮 2 项，均为中等。`e460bafd` 修正 01 必选风险及换仓确认早于授权读取的顺序。核心从任务和已装记录给出确认要求，壳消费预览后先校验决定，核心预留任务时复核。02 从搜索切到“我的”收合多余历史项，返回发现恢复原输入框，系统返回从“我的”回首页。无超范围实现。
- 两轮均验证同一 ref、非空 merge-base 差异、提交及未跟踪清单，分别由全新上下文只读并行检查。排除现场 .gitignore。开发提交 `12039b9d` 和 `eea49e6b`，两次修复后仅测试及记录。两轴各自计数，重合项独立列出。

## 宿主、替身与桌面

核对 Tauri 的 commands.rs 及 lib.rs、GPUI 的 main.rs 和 stores/app_store/{startup,library}.rs、移动的 lib.rs 与 session/{browse,installs,network,sources}.rs，目录、详情、收藏和设置沿用 CoreRuntime 的 catalog、detail、social、settings 门面。通用详情调用 browse_detail，Android 使用 browse_android_detail。共享安装决定在 yezi-core 的 apk_download，Android 设备事实由现有 Kotlin 桥提供。无新增桥方法或桌面命令。根 Cargo.toml、锁文件、两桌面应用、config 和共享种子对基线无差异。

Rust 1.101.0 MSVC，Node 24.14.0，pnpm 10.33.0，Python 3.13.0。独立临时目录、APPDATA、LOCALAPPDATA 和 CARGO_TARGET_DIR，复用依赖缓存副本，Cargo 离线，测试线程 6。桌面与核心在第二轮修复源码上运行，移动宿主在最终提交重跑。桌面前端在第一轮后运行，第二轮未改桌面前端。

| 验证 | 结果 |
| --- | --- |
| `pnpm --dir apps/mobile check` | 类型检查及 11 文件 203 项通过。含无任务详情重试、同页搜索返回、跨标签保持、文档恢复后的下载与安装写回执 |
| `cargo test --locked -p yezi-mobile --lib` | 40 通过。Android 安装、浏览和模拟 iOS 复用 droid、fruit、both 目录，隔离离线启动和重开，覆盖空选、收藏、详情、设备读取失败、无桥、独立查询/授权/卸载、并发启动、失效回执、私有路径失败和关闭。宿主替身不证明 iOS 设备行为 |
| 命令与故障注入 | missing_risk_decisions 两种缺勾选均零原生调用，旧票据拒绝，打开设置只读构建支持。settings_return 覆盖打开失败、重复回查、读失败、预览过期和恢复。revocation_or_failed_recheck 覆盖首查获准再撤权或失败，零提交，重新确认后允许。a_failed_retain 覆盖第二次保留失败，回滚已尝试的两项，修订不变 |
| `cargo test --locked -p yezi-core --lib` | 435 通过、5 忽略。另用 `python -B apps/mobile/tests/https_download.py` 通过固定 TLS 传输 1 项，固定 Bun 核心 3 项另过。真实 NSIS 未跑 |
| `cargo test --locked -p yezi-core --test architecture_guards` | 29 通过，含间接桌面依赖负例。Windows 上 `cargo run --locked -p yezi-core --example android_core_smoke -- C:/Y09AR/smokefinal` 离线命中 LocalSend |
| `python -B scripts/check-android-core.py` | 正常与隔离配置、目标测试检查、库与示例链接通过，AArch64 仅 libc、libdl、libm。未在 ARM64 运行 |
| `cargo test --locked -p yezi-tauri -p yezi-gpui -- --skip test_proxy_ping` | 实际过滤 0。Tauri 45 通过、4 忽略，GPUI 716 通过、11 忽略，和 01-05、开发记录一致。两端离线启动、搜索、扫描、取消、插件切换、退出及滞后测试通过。未在旧提交重跑完整桌面套件 |
| 桌面扩展 | 从两端测试程序执行 `fixed_plugin_packages --ignored --nocapture --test-threads=1`，各通过 1 项。核心执行 `services::plugins::tests::managed::` 同参数。YEZI_TEST_BUN_EXE 对应 config/yezi.toml 的 1.5.0 binary 摘要，YEZI_TEST_PACKAGES 为 plugins.py 从 valid.json 生成的两个离线回显包。GPUI PID 10444、Tauri PID 34920，各自复用并退出 |
| 前端与质量 | `pnpm --dir apps/tauri exec vitest run SettingsView settingsStore src/styles/layout.test.ts countDisplay ipcArgsNaming noDirectInvoke` 184 通过。`cargo fmt --all -- --check`、`cargo clippy --locked --offline -p yezi-mobile --tests -- -D warnings`、`python -B apps/mobile/tests/test_check_apk.py` 8 项通过 |
| Kotlin | Android 工程 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，19 通过、0 跳过。含授权范围、缺值和非法值，安装、文档、代理与已装查询 |

## 构建身份与复验方法

OpenJDK 24.0.2，Gradle 8.14.3，NDK 29.0.14206865，Build Tools 36.0.0。两版都是 com.yezi.mobile.debug 0.4.3 #4003，minSdk 24，目标 36，v2 调试证书 SHA-256 `fc698b08b55a20fc2fd0ff56411f968b0d2b6fde4114dd96bcef4f54e8d0ad5f`。测试环境沿用开发隔离调试签名，以便从 09 原地升级。未用个人签名。

| C:/Y09AR 文件 | SHA-256 | 归属及实测 |
| --- | --- | --- |
| 09.apk | d6b75addb47e2dfa5ef62d98c97eed85af2840958d79ddf20b983c2c4740b2a7 | 4e49d3cd 开发留存基线，x86_64，API 36 |
| product-install.apk | 95cef6fa3bb0af2ec8d33cb89cd3525d435001a8f51a6a3c029db57d887a671b | e460bafd 原样安装版，188601206 字节，API 24、36 |
| product-browse.apk | 1f0c7081617bb784dad0dcddf119cba10a2360bf28941d9537bde7079d16a5fa | e460bafd 原样浏览版，188599962 字节，API 24、36 |
| replay-install.apk | a9498d2bd9f3801a9d179957315eb434528dd0b1778f964564d5aa2a61d32c39 | e460bafd 派生回放安装版，x86_64，API 24、36 |
| replay-browse.apk | 02f7fa1bab70b4eca76afd22285cd67ac573c67c22b512c5079f3f838ce27ac0 | e460bafd 派生回放浏览版，x86_64，API 36 |
| revoke.apk | d35d6605ce9ab3591084418cfdcfa69d419ef50b0ce248773a9cc7022744398b | 09A 开发期同签名测试工具，仅在 36 释放调试包唯一持久读授权 |

从仓库根用 git archive 提取完整提交至空目录，接入本地 node_modules。构建脚本为 package.ps1 和 env.ps1，复跑用新目录，不能沿用 .ok。原样包与回放分开，各自先安装版再浏览版。原样包在 apps/mobile 执行下列步骤，切换前保留各自 APK 和同次 gen/schemas 为 product-install-acl、product-browse-acl。

~~~powershell
$env:ORG_GRADLE_PROJECT_yeziInstall='true'
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
$apk = "src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
Copy-Item $apk C:/Y09AR/product-install.apk
Copy-Item src-tauri/gen/schemas C:/Y09AR/product-install-acl -Recurse
python -B tests/check_apk.py C:/Y09AR/product-install.apk arm64-v8a x86_64
apksigner.bat verify --verbose --print-certs C:/Y09AR/product-install.apk
$env:ORG_GRADLE_PROJECT_yeziInstall='false'
Push-Location src-tauri/gen/android
./gradlew.bat --offline :app:clean
Pop-Location
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
Copy-Item $apk C:/Y09AR/product-browse.apk
Copy-Item src-tauri/gen/schemas C:/Y09AR/product-browse-acl -Recurse
python -B tests/check_apk.py C:/Y09AR/product-browse.apk arm64-v8a x86_64 --browse
apksigner.bat verify --verbose --print-certs C:/Y09AR/product-browse.apk
~~~

两个原样包分别通过双 ABI、主窗口 30 条本地命令、前端白名单、Rust 注册与同次授权核对。安装版 5 项权限，含 REQUEST_INSTALL_PACKAGES 与 REQUEST_DELETE_PACKAGES，具名查询 43、私有回执 1。浏览版 3 项权限，无安装卸载权限、具名查询和回执。回放另以 aapt2 及 apksigner 核对，安装版 44 个具名包和 1 个安装接收器，浏览版均为 0。回放不计原样检查结果。

## 原样 APK 与隔离设备

三台均为本轮空白 AOSP x86_64 AVD，无账号，飞行模式 1、无默认网络。独立 ANDROID_USER_HOME 和 ANDROID_AVD_HOME，-no-window -no-snapshot -no-audio -no-metrics -gpu swiftshader -cores 2 -dns-server 127.0.0.1。设备命令限定 adb -s，先核对 emu avd name。用调试 WebView、系统触控、exec-out screencap 和调试包私有记录交叉验证，安装后核对 base.apk 摘要。

- API 36，Y09AR36，emulator-5584，1080×2400，420 dpi，WebView 133.0.6943.137。在 [09](device/09-settings.png) 用现有命令写 dark、en-US、16、125%、https://mirror.example 和 network 锚点。系统选择 09a.json，含 Android 项目 fixture/yezi09，离线 434 项。依次覆盖[安装版](device/install-settings.png)和[浏览版](device/browse-settings.png)。按渠道运行 life.py、ime.py、doc.py、navigation.py，各自实测。额外传平台、渠道和授权不改变壳能力。安装版可管理，浏览版无入口。
- 系统返回依次关闭说明、设备页。旋转、Home 再进入、WebView 重载前后，安装版 PID 2834、浏览版 3887 各自不变，快照代次 5 到 10，冷文档和访问设置后的监听数分别与对应重载结果相同。视口 412×843、横屏 867×388、软键盘打开 412×548。上缘 63 加 548×2.625 约为 IME 顶部 1499，导航底边 548.19 CSS px，水平溢出 0。两版分别见[安装版](device/install-keyboard-result.png)和[浏览版](device/browse-keyboard-result.png)。
- 两版从发现加载 40 行，滚动至 2115.96，输入 Review09A 后 1 行。系统返回后恢复 40 行、列表高 2672 和原滚动值。[搜索前](device/install2-prefix.png)与[返回](device/install2-restore.png)可对照。再搜索、切到我的、设置、返回我的、切到发现，原词仍在。切到我的按系统返回到[首页](device/browse-return-home.png)。
- 两版依次注入测试代理、不可解析配置、清空，观察 system、unavailable、direct。重读仍保留镜像，系统地址未展示。[安装版失败](device/install-proxy-unavailable.png)和[浏览版失败](device/browse-proxy-unavailable.png)均明确回退直连。展开镜像、收起退出再进入，网络组顶边均为 468.15 CSS px，值保持。09 对照另见[开发期代理失败](../device/09-proxy-unavailable.png)和[撤权](../device/09-revoked-safe.png)。
- 两版用 am instrument -w org.yezi.test09a/.GrantTest，持久授权各自 1 到 0。同步失败、取消重选后旧项目仍命中 1 条。重选后恢复 434 项。[安装版撤权](device/install-revoked.png)与[浏览版撤权](device/browse-revoked.png)不显示文档句柄。浏览版追加 bad.json 内容 bad，[部分成功](device/browse-mixed.png)仅第 2 条失败。选择器挂起时删除坏源，修订 4→5，返回[来源改变提示](device/browse-late.png)。重读保留 1 条源，文档同步 434 项、失败 0。进程 4676 退出、冷开 5020，离线 Review09A 命中 1。
- API 24，Y09AR24，emulator-5586，1080×1920，420 dpi。按[09 复验](../../../android-09-settings/evidence/review/README.md)取官方 x86_64-24_r08.zip，SHA-1 f6559e1949a5879f31a9662f4f0e50ad60181684。原样安装版在[原厂 WebView 52](device/24-webview52.png)仅提示更新，不能正常使用。按[08 方法](../../../android-08-release/evidence/api24.md)从官方 x86_64-34_r04.zip 提取 WebView 113.0.5672.136，摘要 409a16424ec3cf8889bdd0f422b372a4d35a3b55cb46e2e323137c9fba6195e0，更新后两版通过启动、设置、返回与重载。api24.py 实测能力分别为 global 和 unsupported，均保留 APK 下载，直接读授权拒绝。系统模式 0x11→0x21→0x11，两版随动浅→深→浅，PID 各自保持 3154 和 3390，见[安装版](device/24-install-night.png)及[浏览版](device/24-browse-night.png)。未推断精确最低 WebView 版本。

## 隔离固定响应回放

replay.py 只修改回放副本，增加 yezi/fixture 对应 org.yezi.fixture。ClientBuilder 使用临时测试根、禁用代理，仅把样本所用主机解析至回环 18716。local.py 从 code.txt 读取版本，提供仓库、最新 release、APK 和摘要，README 预设 404。仅请求期间对本台 AVD 做 adb reverse，未更改系统信任。样本来自开发期 apk_samples.py 的 --updates --mib 4，证书摘要 b9ae9fd331cf8faa0f3999a789b497114c93458f673b1e11ef0c15e42a8c4dd4。模拟的是网络和目录，系统确认、权限、安装、升级及卸载为模拟器实测。

- API 24，在原样测试完成后重新初始化这台专用 AVD 的回放应用数据。global24.py 用安装版下载核验 #25。确认后显示[全局开关说明](device/replay-24-global.png)，打开[安全设置](device/24-security.png)，返回得到[拒绝](device/replay-24-denied.png)。再次进入，测试系统开关设为 1，返回要求[重新确认](device/replay-24-granted.png)，复位为 0 再确认重新提示。missing.py 在此 AVD 临时移除该键，读取为 null，确认后显示[无法读取](device/replay-24-missing.png)，没有打开设置按钮，恢复为 0。每步安装记录均为空。
- API 36，Y09ARReplay，emulator-5582，1080×2400，420 dpi，WebView 133。flow.py 顺序为 browse、consent、cancel、reclaim、switch、upgrade、remove。回放浏览版核验 #25，摘要 ebbda63474a587dafd19a8890db06d2b978c0f986d3df9af5a56180a562eafb4，[无安装按钮](device/replay-browse.png)。直接调用预览、关联、管理、设置、读授权和更新均 unavailable，安装 stale。换回放安装版先确认再进入本来源授权，拒绝和允许返回都未新增记录。授权前、两次返回后直接读均 unavailable。再次确认到系统页，取消后第 1 条为 cancelled。
- 重试后只回收当前调试进程，pidof 为空，[系统页仍在](device/replay-reclaimed.png)。系统安装后接收器 PID 3151，私有表第 2 条仍 active=1、installed=0。用 adb install -r 切[原样浏览版](device/replay-receipt-browse.png)，连续两读均 disabled，受限命令拒绝，2 条回执合并 SHA-256 前后同为 fcb8202775d937adfb40bcbd9922620015ab98ef6570321c3667b800a314d32d。原样安装版未声明该样本，保持 [unknown](device/replay-receipt-unknown.png)。恢复可见样本的回放安装版，仅第 2 条转为 2|0|1，连续三读均 [confirmed](device/replay-receipt-done.png)。
- 发现更新，核验 #26，摘要 37f5d841a11b08f13b0869aadc15415e1039a8e7f4e2e1c31560b214e7d0a7c5。确认和系统 UPDATE 后第 3 条为 3|0|1。两版样本实装摘要均匹配。[打开应用](device/replay-launch.png)，仅查看[取消关联说明](device/replay-unlink.png)，系统取消卸载仍 confirmed #26，重试确认后 pm path 为空，状态 [removed](device/replay-removed.png)，历史成功记录保留。

## 截图复现与限制

[同数据图](visual.md)每版 81 张，含 12 张桌面参照。Chromium 141.0.7390.37，仅回放固定数据。以 DEMO_OUT_DIR 指定独立目录运行 `pnpm --dir apps/tauri build:demo`，两次移动构建各自指定 MOBILE_OUT_DIR 指向对应 dist。运行 `python -B apps/mobile/tests/render.py <demo> <目录> [场景]`，无参数、--apk、--downloads、--installs、--updates、--settings。09 以基线脚本为主，长名称和设置使用最终脚本 --installs 和 --settings-09。取同一种子前 20 项 Android 项目，安装管理为自有样本。可参照 reference.ps1、rerender.ps1。

同名图尺寸逐对相同。390×844 浅深色首页单一主推，下方更新列表露出更多内容。安装页 320×568、1.4 倍长名称分[目标](after/installs/mobile-long-target.png)与[风险](after/installs/mobile-long-risk.png)滚读。核验失败、多个 APK 候选、待确认和管理分别见 downloads、apk、installs、updates 组。设置组每版 19 张，[中文](after/settings/mobile-narrow-zh.png)和[英文](after/settings/mobile-narrow.png)窄屏 150% 舒适字号允许分行，超出屏幕的设置可滚动，无值与开关重叠。[代理失败](after/settings/mobile-proxy-failure.png)、[撤权](after/settings/mobile-source-revoked.png)保留恢复入口。[设备索引](device.md)另列 78 张，含中英文、系统确认和软键盘。取样与失败分支不替代真机可用性验证。

- **重试记录**。首轮调整授权前置拒绝后，旧测试仍期待 3 次支持探测，实际仅 2 次，更新断言后 38 项通过。次轮两项语言测试因异步返回失败，保留原输入框与词，等待路由落定后 203 项通过。桌面另一个重复的预编译在资源紧张时停止，完整测试在独立缓存执行通过。首次截图引用已不可用的旧 demo，六组导航失败，重建后全部重跑。安装版第一次导航脚本假定首页 history.state 非空，实际根页为 null，改验当前标签和可见标题，两版通过。
- **回放排障**。API 24 原样目录不含样本，首次回放包名为空，下载被拒，核对包摘要后仅重置该隔离 AVD 的测试应用数据再跑。API 36 回收时 pidof 空结果退出码非零，脚本超时。复验无进程、系统安装页及同一未决行后继续。首次回执读取命令引号错误，改用单条 run-as 命令，确认含 cancelled 和 success 后在切换前后重新取摘要。以上失败尝试未计通过。
- **受阻**。没有获准的 ARM64 真机或 Apple 工具链，未做 ARM64 设备、Apple 编译链接、iOS 模拟器或真机验证。API 24 的 52 仅提示更新。正式身份、渠道、签名及地区条件沿用 08，禁止发布调试包。
- **未跑**。API 25 设备、真实第三方下载、真实低内存、厂商系统、TalkBack、Linux、macOS、全工作区和远端 CI。替身覆盖无桥、设备读取失败及异常授权时序。三台 AVD 已关闭，adb devices、正反向转发为空。临时服务停止、测试 TLS 私钥已删除。回放复跑须重建临时根和叶证书并重打回放包。未推送、未发布、未操作个人账号。
