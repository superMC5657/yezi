# Android 03 验收记录

2027-01-01（本机 UTC+8）。开发起点 `db393e25c6c234b9e536a13ac528988003f54ac8`，运行代码 `45150aeab874631de8ce4657bd2dddbe61855d14`，验收脚本和固定样本 `9471e4ec`。测试数据只在临时目录、无账号的本轮 AVD 与浏览器固定响应中使用。APK 与整份日志保留在本地忽略目录 `.dev/android03/final`，不提交签名材料、APK 或数据库。

## 构建与隔离

Windows 10.0.19045 x64 MSVC、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、Tauri Rust/JS 2.13.0、Vite 6.4.3、Vitest 3.2.7、OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、SDK/Build Tools 36/36.0.0、NDK 29.0.14206865、adb 37.0.0。版本 0.4.3，versionCode 4003，最低 API 24、目标 36。按[移动壳指南](../../../docs/guides/android-shell.md)设置进程级环境，使用已安装的 JDK 24。以下在 apps/mobile 串行执行，每次立即复制出 universal 产物。

| 构建命令 | 字节 | SHA-256 |
| --- | ---: | --- |
| `pnpm exec tauri android build --debug --apk --target x86_64` | 84,309,369 | `4e9f3cee899bc0e4ec4b698010778c02e6fd4c4eb4991336fdd318de1239f699` |
| `pnpm exec tauri android build --debug --apk --target aarch64` | 85,391,916 | `a7dd9e343eb5e25691f86131fecfcc627cae3c731d282138d65f6497f064be48` |
| `pnpm exec tauri android build --apk --target x86_64`，临时测试签名后 | 21,553,373 | `18e6a8ed99f6bcb4a9712ed13b341a63554720355b34d6bea91a82510279d0cc` |

- 调试包 `com.yezi.mobile.debug` 分别运行 `python tests/check_apk.py <apk> x86_64` 和 `python tests/check_apk.py <apk> arm64-v8a` 通过。每包唯一原生库为目标 ABI 的 libyezi_mobile.so，6,389 个 DEX 类。仅本地 Android main 可调用九个指定命令。应用权限仅网络、网络状态和包内签名级接收器权限。`cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 未检出桌面安装器、扫描器、叶子插件、GPUI、rfd 或 openssl-sys。
- 性能包使用同一源码的 Release 优化与混淆、独立于调试包的新沙盒 `com.yezi.mobile`。用 keytool 生成本轮一次性测试证书，apksigner sign 签署未签名 APK 后移除临时密钥。证书 SHA-256 `f838fcf52a87386c767175c24fdd8e551007e14975bbd9a89c02458d133f4144`。仅在确认无同名包的 Yezi03 上安装。三包均通过 `apksigner verify --verbose` 和 `zipalign -c -P 16 4`。Release 用 `aapt2 dump badging` 核对 x86_64、API、权限及非调试配置。无正式签名或覆盖升级结论。
- 首次全量宿主测试将隔离 LOCALAPPDATA 放在 Windows Temp 下，桌面 `torn_manifest_still_inventories_and_launches_the_recorded_portable_entry` 失败。单跑仍失败。`is_temp_installer_path` 会拦截含 `\temp\` 的路径。使用同一测试二进制，仅将隔离根改到 `Z:\rust_workplace\yezi03-bede2`，以反斜杠设置独立 roaming、local、tmp 后单跑和全量通过。未更改桌面保护行为。桌面测试子进程移除 Android 和 JAVA_HOME 环境及相关工具路径。

## 设备操作

复用 02 的 AOSP android-36/default/x86_64 rev 2 镜像与 Pixel 6 配置，创建空白 Yezi03 数据目录。Emulator 36.4.9.0、WHPX、Android SDK built for x86_64、Android 16 API 36、BE2A.250530.026.D1、WebView 133.0.6943.137、1080×2400、420 dpi。启动参数 `-avd Yezi03 -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。仅连接 emulator-5578。`adb shell cmd connectivity airplane-mode enable`、`adb shell svc wifi disable`，全程离线。

1. `adb install <x86_64-debug.apk>` 在空白模拟器返回 Success。首轮先验证 LocalSend 无缓存，Home 后 `adb shell am kill com.yezi.mobile.debug`，确认 pidof 为空且 app_details、user_favorites 均空。仅在该测试沙盒执行 `Get-Content .scratch/android-03-catalog/evidence/emulator/cache.sql | adb shell run-as com.yezi.mobile.debug sqlite3 files/yezi/yezi.db`。[固定样本](emulator/cache.sql)仅插入一条本地详情，目录取随包种子，收藏全部由真实 UI 写入。在线响应到缓存的链路另由核心回环 HTTP 测试验证。
2. 初版调试包 `39364df3c3447de9164ca2c9dcb68f6dd674861b9360fc69cb46eb1dd021bb7d` 在运行中切系统字号后返回可能直接退出，PID 3067、3464 均录到 EXIT_SELF，前者退出时另有 EGL/FORTIFY 日志。最终测试包通过 `adb install -r <最终调试包>` 仅覆盖本轮调试包，保留样本，返回 Success。Activity 就地同步字号，避免重建 WebView 和丢失返回处理。下列调试截图来自最终包。
3. `adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.debug/com.yezi.mobile.MainActivity` 返回 COLD。PID 3786，[首页](emulator/home.png)显示精选和最近更新空态。进入发现，打开平台面板，`adb shell settings put system font_scale 1.5`，[面板仍在](emulator/platform.png)，应用行名称 14→21 CSS px。取消 Android，`adb shell input keyevent KEYCODE_BACK` 返回[空平台](emulator/noPlatform.png)。清除条件，进入[大字号详情](emulator/largeDetail.png)。`adb shell cmd uimode night yes`、恢复字号 1.0，系统返回到[发现](emulator/discover.png)，同一 PID。无该进程的 FORTIFY、panic 或控制台错误。
4. [未缓存的 RustDesk](emulator/summary.png)仍有简介和来源。`adb shell input swipe 514 1710 514 745 540` 后[打开 Kazumi 前](emulator/listScroll.png)与[系统返回后](emulator/scrollRestored.png)的 scrollTop 均为 449.905 CSS px。`adb shell wm user-rotation lock 1` 变为 818×388，保留[列表位置](emulator/wide.png)，返回[横屏首页](emulator/wideHome.png)。恢复 lock 0、浅色，竖屏 412×818。
5. 选择[网络应用](emulator/categories.png)与 Android，点搜索框，`adb shell input text LocalSend`。[系统键盘](emulator/keyboard.png)使可用高度从 818 降到 523，导航和结果仍可达。系统返回收键盘，进入[详情](emulator/detail.png)，点击[收藏](emulator/saved.png)，返回恢复[搜索条件](emulator/restored.png)。只读查询 user_favorites 得到 `localsend/localsend`。Home、am kill，确认旧进程消失后重启，PID 4252 的[我的](emulator/mine.png)有一条收藏，[重开缓存详情](emulator/reopened.png)仍显示固定版本、日期、说明和取消收藏。点击后查询为 0。再次回收重启，PID 4394 的[收藏为空](emulator/empty.png)。
6. PID 5558 从调试 WebView 读取[可访问性树](emulator/accessibility.txt)，平台弹层仅暴露标题、选项与关闭，详情标题和动作可读。[真实 IPC 返回](emulator/probe.txt)中各数组为总数、是否有下一页、该页数量、首项 ID。本次 Android 前两页各 20 项，全选 433、Android 53、空选择和无匹配均为 0。离线强制重验保留旧发布并标记过期，未知 APK 状态为 null，无缓存网络请求失败返回 detail_failed。未加载远端图片，图标返回 null 时显示首字母。以上数值仅记录本次结果。已移除调试转发、恢复硬键盘设置并关闭 AVD。前后 `adb devices -l` 均无真机。

## Release 性能基线

同一 Yezi03，飞行模式、默认亮色、竖屏、字号 1.0，调试包在后台已回收。隔离安装签名后的 Release 包，运行 `python .scratch/android-03-catalog/evidence/baseline.py <本轮性能APK> <新的输出目录>`。[脚本](baseline.py)核对设备与已安装文件摘要，保持测试数据库不清空。首次安装启动单列，其后三轮均先 Home 和 force-stop 再冷启。以主机发出 am start 前为零点，连续 `adb exec-out screencap -p`，按收到第一张有具体应用名称和简介的 PNG 计时。含 ADB 与编码开销，约每 250–330 ms 一帧，不能用来推算精确绘制时刻。第二轮可对照 [2,752 ms 仍加载](performance/cold2-02752.png)与 [3,052 ms 有内容](performance/cold2-03052.png)。

| 轮次 | am TotalTime (ms) | 首条本地内容采样 (ms) | 渲染帧 | 卡顿帧 | P50 / P95 (ms) | 主进程 PSS / RSS (KB) |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| [全新数据](performance/cold0-03026.png) | 915 | 3026 | — | — | — | — |
| [1](performance/cold1-02955.png) | 817 | 2955 | 290 | 54 (18.62%) | 34 / 53 | 111996 / 274600 |
| [2](performance/cold2-03052.png) | 879 | 3052 | 291 | 46 (15.81%) | 34 / 48 | 110683 / 272956 |
| [3](performance/cold3-03061.png) | 778 | 3061 | 316 | 30 (9.49%) | 32 / 42 | 110036 / 272592 |

点击[发现](performance/list2-06004.png)，稳定两秒后重置 gfxinfo。竖直往返三次，每次单向 550 ms、停 500 ms，等待 1 秒后采集 `dumpsys gfxinfo com.yezi.mobile framestats` 和 `dumpsys meminfo com.yezi.mobile`。见[启动输出](performance/start.txt)和[帧与内存摘要](performance/stats.txt)。采用系统 Janky frames 字段，另保留 legacy 字段。主进程不含独立 WebView 渲染进程。08 对比中位数为首内容 3052 ms、卡顿 15.81%、P95 48 ms、PSS 110683 KB，包体 21553373 字节。软件绘制模拟器波动明显，不能代表 ARM64 真机。若同条件复测显著变差，先比对本地读取、首屏布局与滚动帧，再用真机确认。03 没有下载通道，重复下载后的磁盘占用留到 08。

## 浏览器视觉对照

Python 3.13、Playwright 1.56、Chromium 141.0.7390.37。`pnpm --dir apps/tauri build:demo` 指向仓库外临时 DEMO_OUT_DIR，`pnpm --dir apps/mobile build`，`python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-03-catalog/evidence/browser`。使用生产前端与固定 IPC，拦截外网。初版脚本在进场动画期间读到中间尺寸与滚动值，稳定后再测。Playwright 角色定位仍能找到 inert 元素，脚本核实其 DOM 属性，实际可访问性树另由模拟器验证。

目视对照 1280×860 的 Tauri [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)与 390×844 的移动[浅色](browser/mobile-light.png)、[深色](browser/mobile-dark.png)。新芽、灰阶、标题、图标衬底、按钮、分组圆角与桌面一致，移动端改为单列摘要和底部触控导航。[发现](browser/mobile-search.png)、[无 APK 的详情](browser/mobile-detail.png)、[我的](browser/mobile-mine.png)和 844×390 [筛选弹层](browser/mobile-filters.png)、[空平台](browser/mobile-landscape.png)均可操作。320×568 检查[字体 140% 无匹配](browser/mobile-large.png)、[离线](browser/mobile-offline.png)、[设备说明](browser/mobile-overlay.png)、[设备信息失败](browser/mobile-unknown.png)、[存储失败](browser/mobile-failure.png)。采样屏幕无横向溢出，触控目标至少 44 CSS px。浏览器截图仅证明布局和固定响应交互。

ARM64 设备未连接。未执行真机安装、最低 API 24 设备、TalkBack 实际语音、线上 GitHub 或图标 CDN 访问、真实低内存压力、Linux/macOS 和远端 CI。无发布操作。
