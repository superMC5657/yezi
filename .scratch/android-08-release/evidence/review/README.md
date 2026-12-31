# Android 08 · 两轮复验与交接

**仅供隔离测试，仍不进入发布评审。** 2027-01-01，Windows 10 19045 x64。两轮均以 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8` 为固定基线。原交付 `df3d7424650dcf24406175250c487dfed98dc148`，修复后产品源码 `3cfbed3681b4428ed0d403a628c3c0444d545eee`，检查脚本复验 `5c5b2179ceae99f3a8155284cb610596d7b8b69d`。构建在提交前启动，与提交的产品文件相同。下述路径均为本机路径，不随仓库分发。

## 08-01 · 固定文件

- 复核[原四包](../candidate.md)的大小、完整 SHA-256、证书、版本码、版本名、ABI、Manifest、JNI、资源和授权均通过。原目录 `C:\Yezi08\final` 保持不变。#4004 → #4005 原测试证书为 `bc2ac254ff500718402c91d65a9ba0d7b1f921183c3329665e020fd1e94fb23a`。首次 PowerShell 复跑把单 ABI 字符串展开为字符，参数检查拒绝，改用数组后四包均通过。
- Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、Python 3.13.0、OpenJDK 24.0.2、Kotlin 2.3.10、Gradle 8.14.3、NDK 29.0.14206865、Build Tools 36.0.0。Cargo.lock、pnpm-lock.yaml 和 Gradle wrapper 两文件的实测摘要与[原表](../candidate.md)相同。按[构建指南](../../../../docs/guides/android-shell.md)配置 JDK、SDK、NDK。仓库根设置 `CARGO_NET_OFFLINE=true`，运行 `python -B apps/mobile/tests/build_candidate.py C:\Yezi08Review-df3d7424\rc 4007`，退出 0。保留 Kotlin 生成代码弃用及 JDK 原生访问警告。
- [构建检查节选](packages.txt)。四包均为安装版 Release，`com.yezi.mobile.test`，叶子测试 0.4.3，API 24–36。单一临时测试签名证书 SHA-256 为 `05c9e2f3c006f7c5373761945e8f261960a9304f27da2263559294b4389e49ca`。本地 keytool 生成，有效期 30 天，脚本退出清理临时密钥。不同轮次不能交叉升级。只证明当轮同源码递增版本码的系统升级。

| 本地路径 | ABI | 字节 | APK SHA-256 |
| --- | --- | ---: | --- |
| `C:\Yezi08Review-df3d7424\rc\test-4006.apk` | arm64-v8a + x86_64 | 42447144 | `3dfab287a2b2b0d7618bc0a4d79d2cd1ab6b324f9072e3eed1b13ef68f641141` |
| `C:\Yezi08Review-df3d7424\rc\test-4007.apk` | arm64-v8a + x86_64 | 42447144 | `df55da81c021cbd2e39d430f4a770c312deb7790fc94fcd38d121d15a0530891` |
| `C:\Yezi08Review-df3d7424\rc\arm64-4007.apk` | arm64-v8a | 20889822 | `ab7f9bdd59952f778e8e9bcb9bc0d0023485441af8612cb5e17f0dfba6e85d55` |
| `C:\Yezi08Review-df3d7424\rc\x64-4007.apk` | x86_64 | 22884571 | `58bfc8db4d5b7fcefc8c045d2795127091d8769b55040cd738b136bdbbc785fa` |

```powershell
$d = 'C:\Yezi08Review-df3d7424\rc'
$cert = '05c9e2f3c006f7c5373761945e8f261960a9304f27da2263559294b4389e49ca'
python -B apps/mobile/tests/test_check_apk.py
python -B apps/mobile/tests/check_apk.py "$d/test-4006.apk" arm64-v8a x86_64 --test-release --cert-sha256 $cert --version-code 4006 --version-name 0.4.3 --sha256 3dfab287a2b2b0d7618bc0a4d79d2cd1ab6b324f9072e3eed1b13ef68f641141
python -B apps/mobile/tests/check_apk.py "$d/test-4007.apk" arm64-v8a x86_64 --test-release --cert-sha256 $cert --version-code 4007 --version-name 0.4.3 --sha256 df55da81c021cbd2e39d430f4a770c312deb7790fc94fcd38d121d15a0530891 --previous "$d/test-4006.apk"
```

## 08-02 · 同一份双 ABI 包的离线设备验证

初始 `adb devices -l` 为空。adb 37、Emulator 36.4.9、WHPX、独立 ANDROID_USER_HOME / ANDROID_AVD_HOME、`-read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -dns-server 127.0.0.1`。API 24 新建 Review08Min，API 36 复制 03 的 Yezi03 测试 AVD。仅在对应覆盖层操作。两者均核对 `emu avd name`、`getprop`、`wm size`、`wm density`、飞行模式 1、无默认网络、无 reverse 转发，`pm path com.yezi.mobile.test` 初始为空。

分别用 `adb -s <序列号> install test-4006.apk` 全新安装，`shell am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.test/com.yezi.mobile.MainActivity` 冷开。首次封装命令的 -a 被 PowerShell 当参数名，传字面量后启动。使用 `shell input` 搜索 LocalSend、点详情收藏、系统返回、点我的，`push test-4007.apk /sdcard/Download/Yezi-4007.apk`。两台都通过系统安装页操作。升级前后用 `dumpsys package` 读版本，按 `pm path` 对 `exec-out cat` 导出的 base.apk 运行 Get-FileHash，均与上表对应双 ABI 摘要相同。截图来自 `exec-out screencap -p`。

| 检查 | API 24 · emulator-5586 · 1080×1920 / 420 dpi | API 36 · emulator-5578 · 1080×2400 / 420 dpi |
| --- | --- | --- |
| 冷开 | Android 7，x86_64、x86。原厂 52 [提示更新](device/24-stock.png)，**无法浏览**。按[原步骤](../api24.md)确认 WebView 文件摘要后在此 AVD 安装 113，[离线读种子](device/24-fresh.png) | Android 16，x86_64，WebView 133，[离线读种子](device/36-fresh.png) |
| 发现 → 收藏 | [键盘](device/24-search.png)收起后进入详情，[升级前](device/24-before.png) | [搜索](device/36-search.png) → [离线概要](device/36-detail.png) → [升级前](device/36-before.png) |
| 来源与取消 | VIEW 打开本地 APK，[全局开关阻止](device/24-denied.png)，取消仍为 #4006。仅在 AVD 允许未知来源，重新打开[系统确认](device/24-confirm.png)，[成功](device/24-done.png)后立即恢复为 0 | VIEW_DOWNLOADS 打开文件，[来源拒绝](device/36-denied.png)。允许 Download Manager，[点取消](device/36-setting.png)后仍为 #4006。再打开文件[确认升级](device/36-confirm.png)，恢复该来源 appop 为 default |
| #4006 → #4007 | 首装时间 UTC 23:48:54 不变，更新 23:50:16，[收藏 1](device/24-after.png) | 首装时间 UTC 23:48:58 不变，更新 23:50:46，[收藏 1](device/36-after.png) |
| Home → `am kill --user 0` → pidof 为空 → 重开 | PID 3477 → 3592，[收藏](device/24-restored.png)可进入[无缓存详情](device/24-backdetail.png)，返回后[横屏](device/24-wide.png) | PID 2523 → 2708，[收藏仍在](device/36-restored.png)。深色横屏[设备信息](device/36-abi.png)读出 16 和 x86_64，[返回我的](device/36-returned.png) |

API 36 普通 shell 的 `pm clear --cache-only` 被系统忽略，日志报无 INTERNAL_DELETE_CACHE_FILES。该次等待在重启 adbd 时中断。仅在隔离 AOSP 镜像用 `adb root` 后重试成功，`du -sk` 缓存 392 → 8 KiB，数据库 inode 352747 未变。清缓存前后查询 `SELECT app_id FROM user_favorites` 都是 localsend/localsend，已恢复普通 adbd。离线 `logcat -d --uid=10152` 526 行，Authorization、Bearer、token=、LocalSend、下载目录、URL、样本包名和致命异常匹配 0 行。`dumpsys netstats detail` 命中一行 uid=10152 set=1，未据此推断联网行为。

## 自动化、隐私与桌面边界

- `5c5b2179` 的 `python -B apps/mobile/tests/test_check_apk.py` 7/7。签前复用完整测试身份校验，重打包按相同 ABI 比较 ELF，签后精确核对唯一证书。签名前后均执行 `zipalign -c -P 16 4`。复验时对留存的未签名 x64 #4007 直接调用 check_alignment 和 check_identity，再用最终检查器按两批各自的证书和摘要复验八包，全部通过。[SDK 验签](signatures.txt)确认新四包各一位签名者，v2、v3 为 true。第二轮仅提取工具命令并补断言，未重签设备实测文件。
- `cargo tree --locked --offline -p yezi-mobile --target <目标> -e normal,build --prefix none -f '{p} {f}'` 对 aarch64-linux-android 和 x86_64-linux-android 只见 mobile、core、catalog、recommend、db、net、assets、model 八个 yezi 包。未见 desktop、scanner、plugins、tauri-plugin-*、native-tls 或 openssl-sys。两目标 release 生成的 acl-manifests.json 和 capabilities.json 与 gen/schemas 及[原核对值](../audit.md)相同。每份新包检查到 20 条主窗口命令、43 个具名查询、1 个私有回调、5 条权限、1582 个 DEX 类。通过安装版资源清单、JNI、回放标识、插件与桌面命令排除检查。
- `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib` 使用隔离 APPDATA、LOCALAPPDATA、TEMP、TMP。移动 21，核心 426 通过，5 默认忽略。[宿主节选](host.txt)覆盖快照、回收、旧任务、换仓、迟到安装预览和回执、离线规则重算、延迟设备查询。另跑 `python -B apps/mobile/tests/https_download.py`，本机临时证书和固定 HTTPS 响应通过。原生工程 `gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks -PyeziInstall=<false|true>` 两配置各 14/14。当前系统 SDK 决定授权范围，冷开仅提供作用域，不查询授权或创建会话。
- `pnpm --dir apps/mobile check` 133/133，其中安装 44 项。旧 Android 7 下载在当前逐来源系统下显示对应授权，拒绝返回不再提交。API 24、25、26、36 作用域与返回确认有固定响应，未做真实系统 OTA。移动安装快照经 [Kotlin](../../../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/yezi/mobile/DeviceInfo.kt) → [Rust 桥](../../../../apps/mobile/src-tauri/src/session/installs.rs) → [弹层](../../../../apps/mobile/src/Installs.tsx)。与原交付相同，Tauri commands 和 GPUI AppStore 从 CoreRuntime 取启动快照，两个桌面端及移动 session/browse.rs 经 social().toggle_favorite 进入核心。业务与恢复规则未改。
- `pnpm --dir apps/tauri build:demo` 和本次 Release 的移动 dist，拦截外网。Chromium 141.0.7390.37 运行 `python -B apps/mobile/tests/render.py <demo> <输出>`，无参数及 `--apk`、`--downloads`、`--installs`、`--updates` 各退出 0，共 60 张。目视对照 [Tauri 浅色](browser/tauri-light.png)、[深色确认](browser/tauri-dark.png)和手机[浅色](browser/mobile-light.png)、[深色](browser/mobile-dark.png)，新芽、标题层级、中性表面、角标与图标一致。[授权范围](browser/mobile-permission.png)和[横屏风险确认](browser/mobile-landscape.png)的操作可见。另测[离线换包](browser/mobile-offline-replaced.png)、[任务详情返回](browser/mobile-list-return.png)、[关闭后迟到失败](browser/mobile-late.png)、[离线更新记录](browser/mobile-offline-updates.png)。这些场景使用固定 IPC。
- [原交付](../README.md)的双桌面路径空差异已钉住 df3d7424，退出 0。相同命令改以 3cfbed36 为终点退出 1，仅 apps/tauri/vite.layout.ts 暴露静态 gutter-min 令牌和 src/styles/layout.test.ts 增加期望，旧 WebView 页面直接取配置，未改 Tauri 页面。`pnpm --dir apps/tauri exec vitest run src/styles/layout.test.ts` 110/110。`git diff --exit-code 474ae06e 3cfbed36 -- .github/workflows apps/gpui apps/tauri/src-tauri crates xtask config scripts Cargo.lock pnpm-lock.yaml` 退出 0。
- Windows 日志根 `C:\yezi-08-desktop-review-df3d7424-myc7k0yp`。沿用[01 检查命令](../desktop.md)及隔离环境，原交付 `cargo test --locked --workspace` 2921 通过、59 默认忽略、0 失败，基线通过项按名称与次数全保留。分包 Core 461（含架构守卫 29）、Tauri 45、GPUI 716，代理 22 通过。默认忽略另补 11 项全过，含 TLS、Bun、GPUI 场景及双壳跨仓对照，未跑余 48 项。双壳默认构建、fmt、Clippy、离线 smoke、stable / preview 标识、发布脚本 16、CI 计划 7、发布语料 4 均通过。默认 `pnpm check` 2591 通过、1 跳过。带夹具首次 3 处文件未就绪，再次 Launchpad 弹窗 1 项失败。含布局修改原样全跑 2592/2592，`pnpm build` 通过，保留 React act 与 GPUI headless 资源提示。未启动桌面产品窗口，未运行 Linux、macOS、远程 CI。

## 性能与复用证据

关闭 API 24，恢复 API 36 普通 adbd、浅色竖屏、字号 1.0，Yezi03 同一覆盖层、2 核 3072 MiB。核对预置测试包和本轮包摘要后只在覆盖层移除，依次新装 [03 复验版](../../../android-03-catalog/evidence/review/README.md)和本轮双 ABI #4007。执行 `python -B .scratch/android-03-catalog/evidence/baseline.py <apk> <目录>`，08 脚本副本只替换 pkg 为 com.yezi.mobile.test。沿用[采样与判读](../perf/README.md)，按实际收到含首个应用名与简介的截图计时，逐对看过相邻帧。以下首内容先列新装，后列三次冷开。其他指标为三次中位数。结束 `adb devices -l` 为空。

| 日志 | 新装 / 冷开首内容 ms | 冷开中位 ms | 卡顿率 | P95 | PSS KB | APK 字节 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [03 · 692642f5](perf/old.txt) | [3120](perf/old-cold0-03120.png) / [3059](perf/old-cold1-03059.png)、[2962](perf/old-cold2-02962.png)、[3036](perf/old-cold3-03036.png) | 3036 | 11.69% | 42 ms | 109510 | 21557471 |
| [08 · 3cfbed36](perf/rc.txt) | [3051](perf/rc-cold0-03051.png) / [2887](perf/rc-cold1-02887.png)、[3090](perf/rc-cold2-03090.png)、[2919](perf/rc-cold3-02919.png) | 2919 | 9.32% | 38 ms | 110939 | 42447144 |

两次中位数之差 117 ms 小于采样间隔。PSS 多 1429 KB，P95 和卡顿率没有明显退化，三轮软件渲染不足以认定提速。双 ABI 多一份 ARM64 库，单独 x64 包比 03 增加 1327100 字节。全量日志与帧在 `C:\Yezi08Review-df3d7424\bench-old`、`bench-rc`。

**原回放证据**。重新核对 [API 24](../api24.md) 和 [API 36](../managed/README.md) 的自有应用回放、[会话](../managed/install.txt)、[30 次 GET](../managed/network.txt)和[重复下载](../perf/disk.txt)。#25 → #26 取消、恢复与拒绝异签等结果属于对应回放包。五轮各 4132 KiB 只指 APK 目录，总数据增加 164 KiB。回放身份、目录与临时信任和原样双 ABI 包不同。未将这些记录计作 #4007 受管安装、重复下载或线上流量实测。[07 逆序场景](../../../android-07-updates/issues/02-check.md)旧 HTTP 被取消，模拟器脚本没观察到要求的逆序，保留该限制。迟到结果另由宿主和固定 IPC 强制复现。

## 08-03 · 决定与后续复验

沿用[01–08 逐项判定、撤回和高版本修复方案](../decision.md)。复核 [Tauri APK 打包](https://v2.tauri.app/distribute/google-play/) 与 [Android 签名](https://developer.android.com/studio/publish/app-signing)。分发地区、签名归属和渠道未定，发布前须确认[开发者验证适用范围](https://developer.android.com/developer-verification)。如选 Play，另核[安装权限用途、声明和自更新限制](https://support.google.com/googleplay/android-developer/answer/12085295)。未登录控制台或对外提交。无正式签名候选，无已发布版本。ARM64 真机、旧 WebView 不可升级环境、原样包受控联网全链、真实低内存回收、API 25 设备仍待验。未执行 09–22。

| 后续范围 | 从 08 复测的入口 |
| --- | --- |
| 09–11 设置、账号、发现 | 用 03 搜索和离线本地目录，切换网络或账号后让旧请求最后到达，核对页面、来源与返回位置 |
| 12–16 详情、收藏、精选、收录、广场 | 由发现、收藏、下载任务分别进详情，复测换仓和离线回退，写操作只给固定响应或受控账号 |
| 17–20 管理、后台、分享、数据 | 用 05–07 的固定 APK 与回执，覆盖重试、回收、关联失效、取消、授权范围、恢复和导出边界 |
| 21–22 自更新与总验收 | 先在空白 ARM64 测试机重复本轮同签升级和原样文件核对。21 另测应用内更新。22 对正式签名、渠道、系统版本、受管应用、隐私及性能重新逐项验收，不跨批混签 |
