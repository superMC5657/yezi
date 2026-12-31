# Android 03 复验记录

本地时间 2027-01-01，固定基线 `db393e25c6c234b9e536a13ac528988003f54ac8`，开发交付 `eda9a4609f8a7a5ebe562059ac33950f523a7d2a`。[两轮审查与修复](review.md)对应 d4a46ea5 和 692642f5。最终被测源码为 `692642f567aafd0e9f245a0d39a804815c6553b0`，部分命令在该提交落盘前以相同工作树启动。完整本地日志、调试 APK 与采样原图在忽略目录 `.dev/android03-review`。仅使用本地回环固定响应、测试数据库、浏览器固定响应和无账号 AVD。

## 自动化验证

Windows 10.0.19045 x64 MSVC、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、Tauri 2.13.0、Vite 6.4.3、Vitest 3.2.7、Python 3.13、Playwright 1.56、Chromium 141.0.7390.37。移动构建按[指南](../../../../docs/guides/android-shell.md)使用 OpenJDK 24.0.2、Gradle 8.14.3、NDK 29.0.14206865、Build Tools 36.0.0 和 adb 37.0.0。宿主 Cargo 子进程移除 Android 和 JDK 环境项，分别在仓库外非 Temp 路径创建隔离 APPDATA、LOCALAPPDATA 和 TMP、TEMP。

- 第一轮先执行 `cargo test --locked -p yezi-core --lib browse_detail_same_repo`，确认空发布重开得到 Unavailable 而非 Empty。新增移动前端测试最初 5 失败。修复后 `cargo test --locked -p yezi-core -p yezi-mobile --lib -- catalog_browse browse_detail session::` 核心 10 和会话 12 通过。前端旧分页模拟仍只给第二页，按同一排序快照返回前两页后验证条目和顺序，原有检查保留，32 项通过。
- 第二轮修前 `pnpm --dir apps/mobile exec vitest run tests/catalog.test.tsx -t 'unverified|dialog outside'` 3 失败。最终 `pnpm --dir apps/mobile check` 类型检查和 36 项通过，`pnpm --dir apps/mobile build` 通过。`cargo test --locked -p yezi-core --lib browse_detail` 6 项通过，含空版本重验和空发布离线复用。
- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --locked --workspace`、`cargo build --locked -p yezi-tauri -p yezi-gpui` 最终均通过。首次工作区测试因仓库内临时 demo 生成 app-icon-small SVG，触发 static_assets_stay_single_source。移至仓库外后重新全跑，架构守卫 29 通过，移动 Rust 14 通过。总计 2,844 通过、0 失败、58 默认忽略。与开发交付日志逐项比对，原 2,841 个通过项均保留。新增分页排序、不完整发布缓存、在线图标重验与离线回退 3 项。
- Tauri 桌面前端在 eda9a460 执行 `pnpm --dir apps/tauri check`，198 文件、2,591 通过、1 跳过，`pnpm --dir apps/tauri build` 和 `pnpm --dir apps/tauri build:demo` 通过。两次修复均未改桌面前端。实际 IPC、GPUI 和共用后端在最终工作区重跑。
- `cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 无 yezi-desktop、yezi-scanner、yezi-plugins、GPUI、rfd、openssl-sys。

## 视觉对照与原生操作

`python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .dev/android03-review/browser` 使用本地生产构建，拦截外网。目视对照 1280×860 Tauri [浅色](../browser/tauri-light.png)、[深色](../browser/tauri-dark.png)，390×844 手机[浅色](../browser/mobile-light.png)、[深色](../browser/mobile-dark.png)、[详情](../browser/mobile-detail.png)和[我的](../browser/mobile-mine.png)。这六张最终重渲染文件与开发证据逐字节相同。新芽、灰阶、标题、图标内衬、按钮与圆角一致，手机用底部导航、单列摘要和可滚动弹层。另存[重载恢复](browser/mobile-restored.png)、[条件搜索](browser/mobile-search.png)、844×390 [筛选](browser/mobile-filters.png)和[空平台](browser/mobile-landscape.png)、320×568 [140% 字号无匹配](browser/mobile-large.png)。脚本核对首屏应用、44 CSS px 触控目标、固定控件纵向范围、滚动控件可达性和横向溢出。浏览器固定响应只证明前端行为。

沿用开发时 Yezi03 AOSP Android 16 API 36 / BE2A.250530.026.D1 / x86_64 / WebView 133.0.6943.137，Pixel 6，1080×2400、420 dpi，Emulator 36.4.9.0、WHPX。启动参数 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`，所有写入在临时覆盖层，原 AVD 保留。仅 emulator-5578。确认原调试包与性能包 SHA-256 均和[开发记录](../README.md)一致。开启飞行模式、禁用 Wi-Fi，确认原测试库只有一条 [LocalSend 固定发布](../emulator/cache.sql)和零收藏。使用 `adb install -r` 覆盖隔离调试包，操作用 adb input，`Page.reload` 重建调试 WebView，读屏证据取自 Accessibility.getFullAXTree。

1. d4a46ea5 上平台弹层重载后[读屏控件为空](emulator/before-fix.txt)。最终包 PID 2753 从[首页](emulator/home.png)进入[设备说明](emulator/device.png)，系统返回到[设备页](emulator/abi.png)、首页、[发现](emulator/discover.png)。打开平台弹层、重载、字号改为 1.5。[重载后读屏树](emulator/platform.txt)有标题、关闭和各平台选项，无背景操作。[触控取消 Android](emulator/large.png)并按系统返回，出现[空选择](emulator/none.png)，清除条件后可读[未缓存的 RustDesk 概要](emulator/uncached.png)。
2. 恢复字号 1.0、系统深色。连续滑动两次时测试驱动发现加载更多仍在屏外，追加一次真实滑动才到达按钮。加载第二页，打开 ZeroClaw，重载文档再系统返回，[打开前](emulator/prefix.png)与[恢复后](emulator/restored.png)均为 40 条、801.905 CSS px。切为[横屏](emulator/wide.png)，818×388，位置保留，未横向溢出。之后恢复浅色、竖屏。
3. PID 3176 打开[分类弹层](emulator/category.png)并重载，实际选中网络应用。软键盘输入 LocalSend，[视口高度](emulator/keyboard.png)从 818 到 523，底部导航和结果可达。从[缓存详情](emulator/detail.png)点[收藏](emulator/saved.png)，SQLite 只读查询得到 localsend/localsend。重载详情后返回，[条件保留](emulator/search.png)。
4. Home 和 `adb shell am kill com.yezi.mobile.debug` 后核实 pidof 为空，再用 `adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.debug/com.yezi.mobile.MainActivity` 冷启。PID 3438 从[我的](emulator/mine.png)进入[缓存详情](emulator/reopen.png)，确认[可访问标题与动作](emulator/reopen.txt)。[取消收藏](emulator/removed.png)后库内 0 条，再回收冷启 PID 3605 [仍为空](emulator/empty.png)。[发现读屏树](emulator/discover.txt)和[离线 IPC](emulator/probe.txt)分开记录。数组依次为总数、是否还有内容、已加载前缀条数和首项 ID。强制重验断网保留同仓旧发布，过期标记为真，APK 状态未知。未缓存的联网查询失败单独返回 detail_failed。设备全程未请求真实 GitHub 数据。

## APK 与同设备性能

在 apps/mobile 依次执行 `pnpm exec tauri android build --debug --apk --target x86_64`、`pnpm exec tauri android build --apk --target x86_64`、`pnpm exec tauri android build --debug --apk --target aarch64`，再构建一次 x86_64 调试包。每次复制 universal 产物。调试包执行 `python tests/check_apk.py <apk> <ABI>`，各包通过 `apksigner verify --verbose`、`zipalign -c -P 16 4`。九个本地命令，调试包仅各自 ABI 的原生库，6,389 个 DEX 类。Release 用 aapt2 dump badging 确认 x86_64、非调试、最低 API 24 和目标 36。权限为网络、网络状态和包内签名接收器。一次性测试证书仅用于本轮性能包，签名后移除密钥。

| 包 | 字节 | SHA-256 |
| --- | ---: | --- |
| x86_64 调试，原生流程截图 | 163,963,588 | `d69ebbfc1afc93b8b2e1799ab7b3923935a167a58f26fb9652a54502793a47b5` |
| ARM64 调试 | 85,414,780 | `446713f40850f83f0b3a0c1d62e823688c7e322b2c1190b096dfd40db9ab5bb5` |
| x86_64 调试，重打包 | 84,330,065 | `01c50b25355f3c96d849427fba46beac6363168923ec4ea6aa9b496183f21e3a` |
| x86_64 Release 性能包 | 21,557,471 | `69939087f8900d9403fea516cfe295a5ec3129af6ed6b6bb80d1dde261b3e981` |

增量打包的 x86_64 调试包在 classes6.dex 与 assets/tauri.conf.json 之间出现约 79.6 MB 的 ZIP 空隙。切换 ABI 后重建同一源码的调试包，Python zipfile 逐项比较文件名和解压内容无差异。重打包后也经 adb install -r 安装并冷启，PID 4954 [离线发现正常](emulator/compact_discover.png)。

确认隔离层内原性能包摘要匹配开发记录后，卸载这一测试包并全新安装本次临时签名包。宿主构建和测试结束、调试包进程退出后执行 `python .scratch/android-03-catalog/evidence/baseline.py <perf.apk> <新目录>`。同一 Yezi03，飞行模式，浅色竖屏、字号 1.0。脚本校验安装摘要、屏幕和 ABI，首次启动单列，之后每次 Home、force-stop、冷启，按 ADB 收到首张有应用名称和简介的屏幕截图计时。进入[发现](performance/list2-06000.png)后重置 gfxinfo，往返滑动三次。保留 [am 输出](performance/start.txt)、[gfxinfo 和 meminfo 摘要](performance/stats.txt)及相邻采样帧。

| 冷启动 | am TotalTime ms | 前一帧 ms | 首条内容 ms | 卡顿帧 / 总帧 | P50 / P95 ms | 主进程 PSS / RSS KB |
| --- | ---: | ---: | ---: | --- | --- | --- |
| 新装 | 920 | [2731](performance/cold0-02731.png) | [3048](performance/cold0-03048.png) | — | — | — |
| 1 | 833 | [2760](performance/cold1-02760.png) | [3014](performance/cold1-03014.png) | 33 / 309 (10.68%) | 32 / 42 | 110662 / 272340 |
| 2 | 843 | [2793](performance/cold2-02793.png) | [3044](performance/cold2-03044.png) | 30 / 312 (9.62%) | 32 / 42 | 109976 / 271496 |
| 3 | 844 | [2759](performance/cold3-02759.png) | [3062](performance/cold3-03062.png) | 33 / 317 (10.41%) | 32 / 42 | 110181 / 271676 |

08 对照保留两组。开发 45150aea 和复验 692642f5 三次中位数分别为首内容 3,052 / 3,044 ms，卡顿 15.81% / 10.41%，P95 48 / 42 ms，PSS 110,683 / 110,181 KB。Release 包体由 21,553,373 增至 21,557,471 字节，差 4,098 字节。读屏采样含约 300 ms 的截屏与传输间隔，8 ms 差异小于采样间隔。软件渲染 AVD 只有三次样本，且本轮使用只读覆盖层，不能据此认定性能提升。PSS 不含独立 WebView 渲染进程。

## 阻塞与未执行

启动前与关机后 `adb devices -l` 为空。ARM64 真机安装、系统事实、冷启、前后台、回收重开和性能受阻。未跑原厂 API 24 WebView、TalkBack 实际语音、真实低内存压力、线上 GitHub/CDN/TLS、Linux、macOS、默认忽略用例和远端 CI。未执行选包、下载、安装第三方应用、升级或正式签名发布。模拟器恢复键盘、字号、深浅色和旋转设置后已关闭，调试转发为空。
