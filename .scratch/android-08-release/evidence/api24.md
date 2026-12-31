# Android 08 · 最低系统版本

2027-01-01，Windows 10.0.19045 x64，开发起点 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8`。仅使用本轮新建的 AOSP 模拟器。下文的设备命令均以 `adb -s emulator-5584` 为前缀。

## 隔离与复验

- 在 `C:\Yezi08-API24` 下独立设置 SDK、`ANDROID_USER_HOME` 和 `ANDROID_AVD_HOME`。OpenJDK 24.0.2、Command-line Tools 19.0、Build Tools 36.0.0、adb 37.0.0、Emulator 36.4.9.0、WHPX。用 `sdkmanager "system-images;android-24;default;x86_64"` 和 `avdmanager create avd -n Yezi08min -k "system-images;android-24;default;x86_64" -d pixel` 创建，SDK 镜像 revision 8。
- `emulator -avd Yezi08min -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 2048 -port 5584 -dns-server 127.0.0.1`。核对 `emu avd name`、`shell getprop`、`shell wm size` 和 `shell wm density`。Android 7.0 API 24，`Android/sdk_phone_x86_64/generic_x86_64:7.0/NYC/4174735:userdebug/test-keys`，ABI 为 x86_64、x86，1080 × 1920，420 dpi。无账号，`shell pm list packages com.yezi` 初始为空。
- `shell svc data disable` 后，从系统快捷面板开启飞行模式。单独发飞行模式广播被系统拒绝，不能用设置字段代替路由检查。`shell dumpsys connectivity` 得到 `Active default network: none`，IPv4 路由和 IPv6 默认路由均为空。用 `shell settings put secure install_non_market_apps 0` 关闭此 AVD 默认开启的未知来源安装。
- 所有界面操作用 `shell input` 触控、输入和返回，截图来自 `exec-out screencap -p`。收藏路径对照 Tauri 的 `commands::toggle_favorite`、GPUI 的 `stores/app_store/library.rs` 和移动壳的 `session/browse.rs`，均经 `social().toggle_favorite` 调用核心 `services/history.rs`。

## WebView 条件

镜像自带 `com.android.webview` 52.0.2743.100。另用 `sdkmanager "system-images;android-34;default;x86_64"` 获取 SDK revision 4 的 `x86_64-34_r04.zip`。用 7-Zip 26.06 依次从 `system.img`、`1.super.img`、`product.img` 提取 `app/webview/webview.apk`，只取 WebView 更新包。系统仍运行 API 24。

`aapt2 dump badging` 核对更新包为 `com.android.webview` 113.0.5672.136，minSdk 24，支持 x86_64 和 x86，文件 SHA-256 为 `409a16424ec3cf8889bdd0f422b372a4d35a3b55cb46e2e323137c9fba6195e0`。从模拟器 `pull /system/app/webview/webview.apk` 后，`apksigner verify --print-certs` 核对两包证书 SHA-256 均为 `a40da80a59d170caa950cf15c18c454d47a39b26989d8b640ecd745ba71bf5dc`。AOSP 源码树里的预编译包与模拟器证书不同，未使用。上述操作只为复现实验室环境。

## 最低版本复现

1. 在自带 WebView 52 上 `install C:\Yezi08\replay.apk`，固定响应调试包 `com.yezi.mobile.debug` 0.4.3 (4003)，SHA-256 `eeea4aed50b78ba7c617e7ecb4c9939f4640f406fd85b357b5ac6b0400256454`。安装成功。[首次启动崩溃](api24/pre-fix-debug.png)，PID 3345。带 `-W` 的启动命令在崩溃时未正常退出，结束了该条等待命令，后续启动改用 `shell am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n <包名>/com.yezi.mobile.MainActivity`，用进程、截图及日志核对实际启动。
2. `install -r C:\Yezi08-API24\WV34\webview.apk` 返回 Success。使用 `shell dumpsys package com.android.webview` 核对更新至 113 后，相同调试包 PID 3508 仍崩溃。两次 `logcat -d -v brief AndroidRuntime:E "*:S"` 均有以下首个异常。故不能把这两次失败归因于前端渲染。

```text
java.lang.NoClassDefFoundError: Failed resolution of: Ljava/lang/BootstrapMethodError;
 at com.fasterxml.jackson.databind.util.ExceptionUtil.isFatal(ExceptionUtil.java:51)
 at com.fasterxml.jackson.databind.util.ExceptionUtil.rethrowIfFatal(ExceptionUtil.java:31)
 at com.fasterxml.jackson.databind.introspect.JacksonAnnotationIntrospector.<clinit>(JacksonAnnotationIntrospector.java:70)
 at com.fasterxml.jackson.databind.ObjectMapper.<clinit>(ObjectMapper.java:375)
 at app.tauri.plugin.PluginManager.<clinit>(PluginManager.kt:74)
 at com.yezi.mobile.TauriActivity.onCreate(TauriActivity.kt:20)
```

修复前 Release 也失败。在 WebView 113 上安装 `C:\Yezi08\apk\test-4003.apk`（`com.yezi.mobile.test` 0.4.3 / 4003，双 ABI，证书 SHA-256 `d7c0b99ae54e7495045c135f2b18d732c69b7ced8a7f100d6dd5c998b86e5dac`，文件 SHA-256 `8229017630a3b803d32bae707ca7379badd0ec36bd8e2e354868b5795225a9b6`）。`install` 返回 Success，`shell dumpsys package com.yezi.mobile.test` 为 x86_64、minSdk 24、targetSdk 36。`pull` 读取安装路径报错，改用 `exec-out cat <pm path 给出的 base.apk>` 重新计算文件 SHA-256 与原文件一致。[冷启动失败](api24/pre-fix-release.png)，PID 4082，仍为 `NoClassDefFoundError: ... BootstrapMethodError`。该测试包无法创建收藏，已从隔离 AVD 卸载，不作为升级前版本。

## 受管测试应用

以下两包来自修复过程中的本地回放副本，均为 `com.yezi.mobile.debug`，使用相同 AVD 和 WebView 113。提供模拟器端证据，不作为最终 Release 联网或正式签名结论。

- 按 [07 隔离回放步骤](../../android-07-updates/evidence/emulator/README.md) 在调试副本注入测试目录、回环解析和临时 CA，`python -B apps/mobile/tests/apk_samples.py <隔离目录> --updates` 生成自有样本。本机 HTTPS 只监听 127.0.0.1:18724。仅在读取固定响应时执行 `reverse tcp:18706 tcp:18724`，安装前执行 `reverse --remove tcp:18706`。调试 WebView 用 `browse_detail` 的 refresh 模式预热 `yezi/fixture`，升级前向调试文档发送一次 online 事件以便触发手动检查，设备全程没有外网路由。服务日志只见 GET 到 `/repos/yezi/fixture`、其 `releases/latest`、`readme`（固定 404）和 `/yezi/fixture/releases/download/v2.{5,6}.0/YeziFixture-universal.apk`。点击、安装和取消均真实经过 UI 和系统。
- `install -r C:\Yezi08\compat.apk`（SHA-256 `af488e981e6978939c6f7f625a3fa45e2a628fbd04ccb23415dd0a959eea6da1`）启动成功，PID 3614。关着未知来源开关时，发现页搜索 Fixture、收藏、核验后确认安装。系统显示[拒绝页](api24/25-denied.png)，点 CANCEL 后叶子[持续待确认](api24/25-cancelled.png)。点重新查询仍为 pending，`shell pm path org.yezi.fixture` 为空。系统 `dumpsys package` 会话 1491307453 仍为 `mSealed=true mPermissionsAccepted=false mDestroyed=false`，未误报成功但无法立即重试。卸载此调试壳后旧会话仍留在该测试 AVD。此失败只发生在未做 Android 7 来源预检的构建上。
- 恢复隔离 AVD 默认的允许未知来源配置后，全新安装 compat.apk。重复[下载核验](api24/fresh-verified.png)，[确认](api24/fresh-confirm.png)后在系统安装页取消，会话 1602412949 状态 cancelled，包仍不存在且[可重试](api24/fresh-cancel.png)。重试创建会话 1156831049。`shell am kill` 未回收测试进程，在系统安装页用 `shell run-as com.yezi.mobile.debug kill -9 4270` 模拟进程丢失，确认 PID 消失，[系统页仍在](api24/fresh-reclaimed.png)。点 INSTALL，PID 4732 读取到 success，[我的应用和本地收藏](api24/fresh-25.png)均恢复。包名 org.yezi.fixture，Release 735，实际版本 2.5.0 #25，已安装文件 SHA-256 `29333dea16f796b0a3145bdbdb0ed1a76a2d1d3223ff540a54354226b140420a` 与样本一致。
- 关闭来源，`install -r C:\Yezi08\compat2.apk`（SHA-256 `827bf9f5402cdf363101a4a4e0aa06c3165db978b3fe32c5341fb91c29b268ec`）后，PID 4979 在「我的」主动[检查](api24/next-update.png)，[核验 #26](api24/next-download.png)。点确认更新得到[全局开关提示](api24/next-closed.png)，打开系统[安全设置](api24/next-setting-switch.png)原样返回，[未授权提示](api24/next-unchanged.png)。再次进入设置，点 Unknown sources 并确认系统警告，返回[要求再次确认](api24/next-ready.png)。两次返回时 `apk_installs.installs` 均为空，原受管 #25 未变。再次确认后才出现[系统更新页](api24/next-system.png)。[取消更新](api24/next-cancel.png)后仍为 #25 的散列。重试确认后[升级成功](api24/next-done.png)，立即关闭未知来源开关。
- 核对 #26 已装文件 SHA-256 `fb83c67cefc3b6bcfb8c2da585a5d7aaca65824ac9b0ed44aa4727fa8f4450bb` 与样本一致，Release 736，显示版本仍为 2.5.0。通过「我的」[打开样本](api24/next-open.png)，从管理页前往[系统卸载](api24/next-remove.png)，[取消](api24/next-remove-cancel.png)后安装状态 confirmed。再次卸载并确认，包路径为空，显示[已移除且保留收藏](api24/next-removed.png)。
- 设备自带的 sqlite3 不识别现有 `installation_ended` 触发器语法。用 `exec-out run-as com.yezi.mobile.debug cat files/yezi/yezi.db` 和对应 WAL 将本轮测试数据库导到主机独立目录，Python SQLite 3.45.3 查询 `SELECT seq,active,installed FROM apk_installs`，依次得到 (1,0,0)、(2,0,1)、(3,0,0)、(4,0,1)，与两次取消和两次成功一致。`SELECT app_id FROM user_favorites` 在卸载前后都只有 yezi/fixture。结束已关闭临时 HTTPS 和 Yezi08min，无端口转发残留。

## 最终测试包实测

产品源码 `b439997f55b596758563636fde95dc982b2da6a5`。两份 [Release 构建](build.txt) 均为 `com.yezi.mobile.test` 0.4.3，minSdk 24，targetSdk 36，arm64-v8a 和 x86_64。两份均用 `apksigner verify --min-sdk-version 24 --print-certs` 和 `aapt2 dump badging` 复核，证书 SHA-256 `bc2ac254ff500718402c91d65a9ba0d7b1f921183c3329665e020fd1e94fb23a`。仅为隔离测试身份。

| 文件 | SHA-256 |
| --- | --- |
| `C:\Yezi08\final\test-4004.apk` | `0a4c7d5eaaba5590d246fb2d786faf2469461cddd33705c8206641aea226b12f` |
| `C:\Yezi08\final\test-4005.apk` | `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242` |

重新按首节命令创建空白 `Yezi08minFinal`，保持镜像、参数、飞行模式和端口一致。确认没有任何 com.yezi 包，默认路由为空，不使用 HTTPS 回放或转发。

1. **旧 WebView 受限。** 分别用 `install` 全新安装 [#4004](api24/stock4004.png) 与 [#4005](api24/stock4005.png)。两次之间仅卸载本轮的测试包。系统 WebView 52 下 PID 2918、3146 均出现 YeZi 品牌和网页组件更新提示，无先前启动崩溃，无法浏览或安装应用。返回可退出。保持 #4005 与应用数据不变，按前述方法将 WebView 更新至 113，PID 3295 [成功离线读取 Czkawka](api24/final-updated-webview.png)。
2. **同签升级通过。** 仅移除此测试包，在 WebView 113 上重新 `install test-4004.apk`，PID 3465。点发现并 `shell input text LocalSend`，[键盘](api24/final-keyboard.png)打开时搜索与底部导航仍可见。系统返回收起键盘，在[未缓存详情](api24/final-old-detail.png)点收藏，回到「我的」有 [1 条 LocalSend](api24/final-before.png)。执行 `push test-4005.apk /sdcard/Download/test-4005.apk` 和 `shell am start -W -a android.intent.action.VIEW -d file:///sdcard/Download/test-4005.apk -t application/vnd.android.package-archive`。未知来源关闭，系统[阻止安装](api24/final-system-refusal.png)，取消后仍为 #4004。仅在此 AVD 用 `shell settings put secure install_non_market_apps 1` 允许安装，再次触发同一 Intent，手动点[系统更新确认页](api24/final-system.png)的 INSTALL。[安装完成](api24/final-upgrade.png)立即关闭该开关并核对为 0。点 OPEN，PID 3783，「我的」仍有[同一收藏](api24/final-after.png)。
3. `shell dumpsys package com.yezi.mobile.test` 实测 `primaryCpuAbi=x86_64`，`versionCode=4004 → 4005`。设备 UTC `firstInstallTime=2026-12-31 23:21:25` 未变，`lastUpdateTime` 从 23:21:25 变为 23:22:03。用 `shell pm path` 定位升级后的 base.apk，经 `exec-out cat` 导出并用 `Get-FileHash` 确认与表中 #4005 完全一致。
4. **系统栏、返回和进程恢复通过。** #4005 在「我的」点设备再打开[说明](api24/final-help.png)。`shell input keyevent 4` 依次返回[设备页](api24/final-device.png)和「我的」。`shell settings put system accelerometer_rotation 0`、`shell settings put system user_rotation 1` 切[横屏](api24/final-wide.png)后返回[首页](api24/final-homewide.png)，侧面系统栏、底部导航和操作区各自独立。恢复 `user_rotation 0`。回桌面后 `shell am kill com.yezi.mobile.test` 提示 Invalid packageName，改用 `shell am kill --user 0 com.yezi.mobile.test`，日志 `Killing 3783:com.yezi.mobile.test/u0a64 (adj 700): kill background`，`pidof` 为空。重新打开，PID 4055 [收藏保留](api24/final-restored.png)。`shell settings put system font_scale 1.35` [放大后](api24/final-scale.png)仍可见导航与收藏，再恢复 1.0。
5. 在 `shell am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:com.yezi.mobile.test` 的 Storage 页只点 CLEAR CACHE，缓存 [116 KB](api24/final-cache-before.png) → [0 B](api24/final-cache-after.png)，Data 均为 5.90 MB。再次退后台并回收进程，PID 4339 [重开仍有收藏](api24/final-cache-reopen.png)。从「我的」连续返回两次，`dumpsys window` 的 mCurrentFocus 为系统 Launcher。仅卸载本轮测试包，再 `install test-4005.apk`，PID 4519 [全新离线首启读到 frp](api24/final-fresh.png)。结束时默认网络为 none，`reverse --list` 为空，`emu kill` 后确认端口对应设备已离线。
6. 对照本轮 [Tauri 浅色](browser/tauri-light.png)，手机的绿色新芽、中性画布、标题层级、计数角标与单色操作图标一致。手机改用三项底部导航与单列内容，窄屏名称和简介按行收束，未见系统栏或键盘覆盖控件。SwiftShader 下日志有 `eglChooseConfig` 和 `Invalid first_paint` 报告，上述截图中内容已渲染，未用该日志推算性能。

**限制。** API 24 自带的旧 WebView 无法完成浏览，未具备兼容 WebView 的设备保持受阻。仅实测上述两个组件版本，不外推最低可用 WebView 版本。`cmd uimode night yes` 在此系统返回 `No shell command implementation`，API 24 深色未验证。该系统未接真实外网、账号、第三方应用或 ARM64 真机，未运行 API 25。受管应用验证使用隔离调试构建，未用最终双 ABI 包连接真实发布仓或安装第三方 APK。
