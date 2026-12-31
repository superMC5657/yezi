# 2027-01-01 · Android 02 模拟器离线实测

Windows 10.0.19045 与 WHPX，Emulator 36.4.9.0，adb 37.0.0，隔离 AVD Yezi02（Pixel 6 配置，1080×2400，420 dpi）。Google AOSP `system-images;android-36;default;x86_64` rev 2，Android 16，BE2A.250530.026.D1，WebView 133.0.6943.137。启动参数 `-no-window -no-audio -no-snapshot -no-boot-anim -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。仅操作 emulator-5578 和测试包 com.yezi.mobile.debug。无 ARM64 真机。

## 启动与生命周期

开发基线 `abfa0fe8`，实测 APK 在首次实现提交 `d6ffb473` 前生成，以 SHA-256 `E2146153242F9AC30C0512646EAFA830A03CBC071CA57D6B9845592620045379` 标识。每轮重新安装前只移除本 AVD 上本次生成的测试包。

```powershell
$env:ANDROID_SERIAL = "emulator-5578"
adb shell cmd connectivity airplane-mode enable
adb shell svc wifi disable
adb install .dev/android02/x86-5.apk
adb shell input tap 540 1060
```

- 安装返回 Success。在[启动器](launcher.png)的应用抽屉定位到「叶子测试」后点击。PID 4655 先显示[读取中](loading.png)，再显示「当前离线，显示本地目录」和重试按钮。调试 WebView 实测 `navigator.onLine=false`，`get_startup_snapshot` 返回 12 行，首项 RustDesk、第四项 LocalSend、末项 Czkawka，`host_quotas=[]`。点击重试后 logcat 中 `sync sources=1 failed=1 updated=false count=433 ms=24 force=true`，内容保留。
- `adb shell getprop ro.product.model` → Android SDK built for x86_64，`ro.build.version.release` → 16，`ro.product.cpu.abilist` → x86_64。真实 `device_info` 返回 `{"system_version":"16","abis":["x86_64"]}`，与[设备页](device.png)及系统一致。
- 向上滑到列表底部，切到设备页后打开说明。连续三次 `adb shell input keyevent KEYCODE_BACK` 依次关闭说明、回首页保留滚动位置（scrollTop 153.52）、焦点交给 QuickstepLauncher。执行 `adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.debug/com.yezi.mobile.MainActivity`，返回 HOT。
- 用 `adb shell wm user-rotation lock 1`、`adb shell cmd uimode night yes` 核对[横屏浮层](landscape-dialog.png)，再用 `wm user-rotation lock 0` 核对[竖屏深色](dark.png)。WebView 可用视口 412×818 → 818×388 → 412×818 CSS px，无水平溢出。热切换深色后应用内容已切换，系统栏仍浅色。
- Node 24 通过 adb forward 接通本地调试 WebView，用 DevTools Page.reload 重载文档。首次启动、热回、两次旋转、重载后各额外调用一次真实快照，generation 依次 2、4、6、8、10，每次 12 行，PID 保持 4655。`adb logcat -d --pid=4655` 只见各一次 getDataDir 与 getCacheDir，无 Tauri/Console 异常。探针只能观测实际快照与路径调用，内部订阅数量另由自动化测试验证。
- Home 后 `adb shell am kill com.yezi.mobile.debug`，ActivityManager 记录 `Killing 4655:com.yezi.mobile.debug/u0a153 (adj 700): kill background`。同一启动命令返回 COLD，PID 5061，generation 2，[飞行模式重开](offline-reopened.png)仍显示 12 行。`adb shell run-as com.yezi.mobile.debug ls -lai files/yezi` 显示数据库 inode 352542 未变。此项为系统命令回收后台进程，未制造真实低内存压力。

## 故障与键盘补测

独立测试构建 SHA-256 `84D9E3F96F03CB876D4DE62FFEE3F34C62C2C9AD3379BF7BF08B77730DE8230A`，相同 AVD 与飞行模式。该包在 Page.reload 时曾有 runCallback 控制台错误，重载后能读快照。上段构建复测未再出现。

- 在本地调试 WebView 的 React 命令封装处仅将首次设备读取替换为拒绝的 Promise。[设备不可用](probe-device-error.png)时实际目录仍有 12 行，返回首页可见，设备页重试恢复 16 和 x86_64。此项模拟 UI 收到失败，未让 Android 系统调用本身出错。
- 页面没有输入框。仅在调试 DOM 中临时插入输入框，点击唤起[系统键盘](probe-ime.png)，`dumpsys input_method` 的 mInputShown=true。WebView 高度从 818 降为 523 CSS px，滚动区从 706 降为 411，底部导航在键盘上方。
- Home 后 `am kill` 回收 PID 3468。adb shell 的 `pm clear --cache-only` 被系统以缺少 INTERNAL_DELETE_CACHE_FILES 忽略，改用 Android 设置的「叶子测试 → Storage & cache → CLEAR CACHE」。[清理前](probe-cache-before.png) 225 kB，[清理后](probe-cache-after.png) 0 byte，用户数据 6.64 MB 不变。run-as 核对 cache 已空，files/yezi/yezi.db inode 352537 不变，PID 4282 冷启动重建 cache/yezi 并读出 12 行。
- 仅在隔离包内通过 run-as 暂时将空 cache/yezi 目录换成同名空文件。PID 4413 启动显示[目录错误](probe-path-error.png)，恢复原目录后点击重试，同一 PID 读出 12 行。

## 9d6bd1bd 最终包复验

代码基线为 `abfa0fe8`，移动壳为 `d6ffb473`，系统栏处理为 `9d6bd1bd`。两次 APK 命令分别在 apps/mobile 串行运行，均为同一隔离应用 ID。合并后的 [Manifest](arm64-manifest.xml) 两份逐字节相同。实际安装只用 x86_64。

| 命令 | SHA-256 |
| --- | --- |
| `pnpm exec tauri android build --debug --apk --target aarch64` | `1fd64d972273b4c3fe1e93078c311ca5de92a99ba4a5f7f1d0565e087e6d4c1b` |
| `pnpm exec tauri android build --debug --apk --target x86_64` | `c933056052453f574930c3a5b46e3a195a4fa6a49598eb33b90e1360a090076b` |

### dev 与本地资源

关闭开机动画时 `sys.boot_completed=1`、`init.svc.bootanim` 为空，CLI 停在 Gradle 成功之后。手动安装 x86_64Debug 验证了 Vite。相同 AVD 去掉 `-no-boot-anim` 重启，`init.svc.bootanim=stopped` 后在 apps/mobile 重跑 `pnpm exec tauri android dev`，自动 Streamed Install 成功并拉起 MainActivity。PID 1865 在 WebView 上读到 /@vite/client 和 /src/main.tsx，返回 12 条和 16 / x86_64。Ctrl+C 停止开发服务器后用嵌入前端的 APK 做以下验收。

### 设备操作

1. 关闭 Wi-Fi，开启飞行模式，仅卸载本次 AVD 的调试包。执行 `adb install .dev/android02/YeZi-0.4.3-x86_64-debug.apk` 返回 Success。抽屉定位「叶子测试」后 `adb shell input tap 540 1082`，PID 3619 的[离线首页](finalCold.png)显示 12 条。探针 generation 2。真实[设备页](finalDevice.png)显示系统版本 16 和 ABI x86_64。
2. `adb shell cmd uimode night yes` 热切换后[竖屏深色](finalDark.png)系统栏已随画布变暗，状态栏采样为 #0F0F0F，系统图标变亮。再执行 `adb shell wm user-rotation lock 1` 打开[横屏说明](finalWide.png)，generation 4，侧边系统栏与浮层无重叠。恢复竖屏打开设备说明，三次 KEYCODE_BACK 分别关闭说明、回到列表、焦点回 QuickstepLauncher。
3. 前述 am start 返回 HOT，PID 不变，探针 generation 7。通过本地调试协议 Page.reload 后 generation 9，12 行。`adb logcat -d --pid=3619` 仅各一条 getDataDir 和 getCacheDir，无 runCallback 或异常。Home 后 `adb shell am kill com.yezi.mobile.debug`，重开返回 COLD，PID 3980、generation 2，[仍有离线内容](finalReopen.png)。数据库 inode 352543 前后一致。
4. `adb shell cmd connectivity airplane-mode disable`、`adb shell svc wifi enable` 后，[自动刷新成功](finalOnline.png)。同一 PID 3980 读到 generation 4。私有日志为 `sync sources=1 failed=0 updated=true count=437 ms=4391 force=false graduated=0`。在隔离临时目录只读检查 run-as 取出的测试数据库与 WAL，catalog_apps 从 433 到 437，出现 internal:catalog-official-supplement，官方快照仍无 ETag，同步日为空。按 `crates/yezi-catalog/src/github/catalog_service/sources.rs` 和 `crates/yezi-core/src/services/catalog_sync.rs`，这是官方清单的 HTTPS 镜像回退。再次离线回收重开 PID 4293，数据库仍有 437 条，首批仍有 12 条。
5. 同一网络上前一包 PID 5061 首次自动刷新失败，保留 433 条，手动重试[成功](online.png)，耗时 2966 ms。模拟器将 raw.githubusercontent.com 解析至 127.0.0.1，adb reverse 绑定 443 被拒，未建立转发。核心走原有 HTTPS 镜像，无自签 CA 或跳过证书验证。以上支持 Android x86_64 镜像 TLS 成功，不支持官方首跳、ARM64 TLS 或真机启动结论。
