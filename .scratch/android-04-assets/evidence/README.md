# Android 04 · APK 选择验收

2027-01-01，本地 dev-android。基线 `cd90ddbcd7df33ee5d6f5ce45763cec81da56a30`，被测源码 `c997f6aa552628a2bea3b1337f38525ce8ffb78b`。构建和设备操作使用该提交落盘前相同的生产代码。最后补了包名变更、迟到响应的核心测试。日志和调试包留在本地忽略目录 `.dev/android04`。

## 范围和验证环境

Tauri 的 152 个注册项中，`get_app_details` 经 commands.rs 到 DetailFacade，AppDetailModal 读取宿主动作和目标。GPUI 的 modals/app_detail 也调用 `core.detail().get_app_details`，安装确认和重试保留同一发布目标。移动壳沿用 `browse_detail` 命令和内置 DeviceInfo.kt，设备事实由壳读取，WebView 不提交 ABI、下载地址或包名。三端共用详情决议、原始文件名、同版索引和资产身份计算。只有移动详情调用 APK 排序。桌面保留原有动作和默认资产。

- Windows 10.0.19045 x64 MSVC，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Tauri CLI 2.11.4、Rust/JS 2.13.0，Vite 6.4.3，Vitest 3.2.7。宿主测试在仓库外新建独立 APPDATA、LOCALAPPDATA、TMP 和 TEMP，清除子进程 Android/JDK 环境。仅临时数据库、本地回环 HTTP 或固定响应。
- [移动构建环境](../../../docs/guides/android-shell.md)使用 OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、NDK 29.0.14206865、SDK 36、Build Tools 36.0.0 和 adb 37.0.0。版本 0.4.3，versionCode 4003，最低 API 24，目标 API 36。
- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo build --locked -p yezi-tauri -p yezi-gpui` 通过。双端默认构建，桌面安装、仅下载、插件和两壳依赖保持原样。`cargo test --locked --workspace` 首轮 2,858 通过，补齐两项测试后在 c997f6aa 重跑，2,860 通过、0 失败、58 默认忽略。
- `cargo test --locked -p yezi-core --lib catalog_detail::browse` 14 项通过。固定回环 Release → SQLite → 重开 → 强制刷新，断言相同原始证据产生相同候选和指纹。对同名换包、换 tag、换仓、项目不符、设备顺序或系统版本更改、摘要变更、包名变更、旧仓 HTTP 延迟返回分别断言旧选择不可复用。未收录项目可浏览。原始资产索引中的文件只有名称时可解释排除原因，缺失的候选不会被重建。
- `cargo test --locked -p yezi-assets` 47 通过，写快照测试默认忽略。058 决策快照覆盖 435 组、7,678 个文件，Windows、macOS、Linux 各两种宿主架构。50 组含 APK 的样本另作三套设备列表、逆序和错误旧展示字段回放。工作区验证包括桌面来源指纹兼容、仅下载精确选择、资产删除、取消、校验、两个桌面壳及 29 项架构守卫。
- `pnpm --dir apps/mobile check` 类型检查及 45 项通过。目录通知到达后即重读，快照失败、手动刷新跨旋转、同名异凭据、切换项目、无包名和迟到响应均有覆盖。`pnpm --dir apps/tauri check` 198 文件、2,591 通过、1 跳过，`pnpm --dir apps/tauri build` 通过。桌面测试输出已有 React act 警告。
- `cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 未检出 yezi-desktop、yezi-scanner、yezi-plugins、GPUI、rfd 或 openssl-sys。

## APK 与隔离设备

在 apps/mobile 依次执行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 `pnpm exec tauri android build --debug --apk --target aarch64`，逐包复制 universal 输出。`python tests/check_apk.py <apk> <ABI>`、`apksigner verify --verbose`、`zipalign -c -P 16 4` 均通过。各包仅一个对应 ABI 的 libyezi_mobile.so，6,389 个 DEX 类，权限只有网络、网络状态和包内签名接收器。仍为 9 个本地 main 命令，无下载、安装、授权命令。Gradle 提示弃用项，JDK 提示原生库访问，构建与签名验证成功。

| 调试包 | 字节 | SHA-256 |
| --- | ---: | --- |
| x86_64 | 164541620 | `0bad7c6d5eb559c2cb1a126f167efdd2032031d3c808b3b54da2f49881732127` |
| arm64-v8a | 86002100 | `c9f3c848c4d7dae9b090acb7610d0616d35866dec9c0286be7844bd5d0a07a0a` |

使用[上阶段 AVD](../../android-03-catalog/evidence/review/README.md) 的只读临时覆盖层。Emulator 36.4.9.0，WHPX，AOSP Android 16 API 36，BE2A.250530.026.D1，WebView 133.0.6943.137，1080×2400、420 dpi。启动参数 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。等 sys.boot_completed=1，确认 emulator-5578、飞行模式、Wi-Fi 关闭、原测试包摘要与 03 记录相同、仅一条 LocalSend 固定发布且无收藏。只向覆盖层的 com.yezi.mobile.debug 执行 `adb install -r`，返回 Success。

1. 应用停止时，`python .scratch/android-04-assets/evidence/emulator/fixture.py` 生成[四条固定详情](emulator/fixture.py)，核对后将 SQL 传入 `adb -s emulator-5578 shell run-as com.yezi.mobile.debug sqlite3 files/yezi/yezi.db`。故意为不同 APK 填同一旧 arch 和 recommended。每条的版本均为 v0.4-fixture，资产 URL 只作身份字段。没有下载或运行任何候选。
2. `adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.debug/com.yezi.mobile.MainActivity` 冷启 PID 2099。用 adb input 触控和系统返回，adb exec-out screencap -p 截图，调试 WebView 只读页面和可访问性树。设备 [ABI](emulator/device.png) 与 getprop ro.product.cpu.abilist 都是 x86_64。[真实 IPC](emulator/probe.txt) 记录四条缓存详情的投影。LocalSend [匹配 x86_64](emulator/exclusions.png)，ARM64、ARM32、校验文件分别说明原因，可[手选通用包](emulator/universal.png)。
3. 系统返回，RustDesk 的 [两个渠道](emulator/variants.png) 都未预选。触控 [选中 play](emulator/picked.png)，[可访问控件](emulator/picked.txt) 包含名称、架构和状态。`adb shell cmd uimode night yes`、`adb shell wm user-rotation lock 1` 后[深色横屏](emulator/wide.png)保留选择。恢复竖屏，从发现搜索 [Kazumi](emulator/none.png) 仅有不可选原因，[Mihon](emulator/unknown.png) 标注待检查，未自动选择。离线刷新按钮禁用，直接调用真实 browse_detail 的 refresh 模式得到[离线失败回退](emulator/refresh.txt)，原版本可读、候选为空。
4. 再次选 RustDesk play，仅在临时库将该行 release_json 和 releases_json 的资产 ID 102 同步改为 902，未改名称、tag 或 Release ID。横竖屏触发重新读取，[两个选项均未选中](emulator/rebound.png)，[同批候选的指纹](emulator/rebound.txt)均变化。再选 play 后，在测试库的 catalog_apps 与 split_release_sources 将发布仓设为 fixture/moved。故意保留旧详情并旋转，旧仓与当前仓冲突，批量探针在该项收到命令拒绝，[页面显示来源待确认](emulator/moved.png)，无选择。停止进程，仅清除此夹具旧发布字段，冷启 PID 2757 后[显示新仓和本地概要](emulator/newsource.png)。直接修改隔离库仅用于制造不一致，真实清单事务及请求迟到另由核心测试验证。
5. 完成后关闭临时 AVD，adb forward --list 为空，adb devices -l 无设备。全程未写入原 AVD、个人账号或用户应用。

### 模拟器固定 Kotlin 输入

另在忽略目录复制本次构建的 java 源集，Gradle 临时 init 脚本仅将 app 的 main.java 源集指向副本，替换 DeviceInfo.read 的 ABI 返回数组。原仓库 Kotlin 文件保持 Build.SUPPORTED_ABIS。执行 `gradlew.bat --offline -I <临时脚本> :app:assembleUniversalDebug -x :app:rustBuildUniversalDebug -PabiList=x86_64 -ParchList=x86_64 -PtargetList=x86_64`。两包与原 x86_64 包的原生库 SHA-256 前 16 位均为 564d7167e4597807。均只在同一临时覆盖层安装，冷启后从发现打开 LocalSend。

- PID 2937，空数组模拟设备读取失败。[IPC](emulator/empty.txt) 返回 device=null，专用包为 device_unknown，[页面](emulator/empty.png)只推荐显式 universal。APK SHA-256 `79c4987154da1ab1b193964195c6f721c296150bc9319e9154fea64835240149`。
- PID 3088，按 arm64-v8a、armeabi-v7a、x86_64 顺序返回。[IPC](emulator/ordered.txt) 与[页面](emulator/ordered.png)顺序一致，首选 ARM64。APK SHA-256 `543005efcfba137774ca6bda504cc7365a8408fbbc12125a226c8f470408fb3a`。这两次是测试输入，均未运行 ARM64 原生代码。

## 浏览器目视对照

Python 3.13、Playwright 1.56、Chromium 141.0.7390.37。使用仓库外独立 DEMO_OUT_DIR 和 MOBILE_OUT_DIR，执行 `pnpm --dir apps/tauri build:demo`、`pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR` 和 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-04-assets/evidence/browser --apk`。不带 --apk 复跑 03 原流程，输出至临时目录。两次通过。只加载本地构建和固定 IPC，屏蔽外网。

Tauri 1280×860 [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)构建资产对照手机 390×844 [推荐](browser/mobile-recommended.png)、[变体](browser/mobile-variants.png)、[选中和排除项](browser/mobile-selected.png)、[无可选包](browser/mobile-excluded.png)。灰阶、字重、分组圆角、选用与已选层级一致，手机整行可点。844×390 [横屏](browser/mobile-landscape.png)保留选择，320×568、140% 字号的[设备缺失和长文件名](browser/mobile-unknown.png)正常换行。检查触控目标至少 44 CSS px、无横向溢出。刷新保留同一标识，凭据变化后旧选项消失。浏览器不证明原生 ABI 和安装行为。

## 未验证及交接

没有连接 ARM64 真机，真机 ABI 顺序、候选、变体、切换项目与刷新仍需实机验收。未跑 API 24、macOS/Linux 原生桌面环境、真实在线源、正式签名、远端 CI 或发布。没有 APK 内容核验、下载、系统安装或权限请求。缺少 Release 身份的来源和旧缓存仍可浏览，不能凭文件名还原凭据。后续消费选择时须按当前设备和来源重读候选并核对 key。现有本地标识符未得到用户核对，明确核对凭据的写入入口归 15。
