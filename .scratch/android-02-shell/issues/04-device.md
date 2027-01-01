# Android 02-04 · 在设备验收启动与返回

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-02](02-bootstrap.md)、[02-03](03-native.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核安全区、前后台和分层返回。

## 交付

连接启动页和设备能力，处理系统栏、键盘、返回与进程重建。分别记录设备型号、系统、ABI、构建与安装命令。

## 验收

- [ ] ARM64 真机完成首次安装、离线冷启动、旋转、后台返回及进程回收重开。
- [x] 模拟读取设备信息失败时仍能浏览本地目录。记录模拟器补充结果和未覆盖项。

## Comments

### 2027-01-01 · 模拟器和浏览器通过，ARM64 真机受阻

基线 `abfa0fe8`，被测 `d6ffb473`、`9d6bd1bd`。Windows 10 x64 WHPX，Emulator 36.4.9.0、adb 37.0.0，Pixel 6 配置的 Yezi02，系统型号 Android SDK built for x86_64，Android 16 API 36、x86_64、WebView 133，1080×2400，420 dpi。完整命令、APK 哈希及原始图见[设备记录](../evidence/emulator/README.md)。

- apps/mobile 中 `pnpm exec tauri android dev` 自动安装、拉起并加载 Vite。最初禁用开机动画导致 CLI 一直等待，保留开机动画重启 AVD 后通过。开发服务器已停止。离线用 `pnpm exec tauri android build --debug --apk --target x86_64`、`adb -s emulator-5578 install <apk>` 全新安装 com.yezi.mobile.debug，从启动器点「叶子测试」。最终包首启 PID 3619 离线 12 条，横竖屏、热切深浅、返回顺序、前后台 HOT、调试 WebView 重载通过。Home 后 `am kill` 再启 COLD，PID 3980，数据库 inode 352543 保持。联网后自动同步，第二次离线重开 PID 4293 仍可浏览。
- 首轮发现热切深色后系统栏仍亮，最终 [深色竖屏](../evidence/emulator/finalDark.png) 与 [横屏说明](../evidence/emulator/finalWide.png) 已同色并避让系统按钮。另用真实软键盘和临时输入探针检查导航避让，用固定失败替代设备读取验证仍可浏览并可重试。未添加测试专用产品入口。
- 浏览器对照使用 Python 3.13、Playwright 1.56、Chromium 141、Vite 6.4.3。运行 `pnpm --dir apps/tauri build:demo`、`pnpm --dir apps/mobile build`、`python apps/mobile/tests/render.py <DEMO_OUT_DIR> .scratch/android-02-shell/evidence/browser`。固定响应且拦截网络，320×568、390×844、844×390 与 1280×860 的 [Tauri 浅色](../evidence/browser/tauri-light.png)、[深色](../evidence/browser/tauri-dark.png) 目视对照。新芽、灰阶、标题角标、平铺行、图标底板、按钮和弹层一致，触控目标至少 44 CSS px，实测滚动保留、失败重试及浮层返回。浏览器图不作为 APK 或真实 ABI 证据。
- `adb devices -l` 无 ARM64 真机，隔离 AVD 仅支持 x86_64。ARM64 调试 APK 已构建，未安装到真机，未跑真机冷启动、旋转、前后台、低内存回收和 TLS。API 24 原厂 WebView 也未实测。模拟器用后台 am kill 回收，未施加低内存压力。后续在独立 ARM64 设备依[指南](../../../docs/guides/android-shell.md)补验。

### 2027-01-01 · 模拟器和浏览器复验通过，ARM64 真机受阻

固定基线 `abfa0fe8`，被测 `d192a8ff`，APK 摘要见 02-03。Windows 10 x64 WHPX、Emulator 36.4.9.0、adb 37.0.0、Tauri CLI 2.11.4。复用 Android 16 API 36 系统镜像及 Pixel 6 配置，新建无账号的 Yezi02Review，emulator-5578，Android SDK built for x86_64、x86_64、1080×2400、420 dpi、WebView 133.0.6943.137。仅操作此 AVD 的调试包。

- `adb shell cmd connectivity airplane-mode enable`、`adb shell svc wifi disable`，确认无本包后 `adb install <x86_64.apk>` 返回 Success。打开抽屉定位「叶子测试」，`adb shell input tap 540 1082` [离线冷启动](../evidence/review/cold.png)，PID 2989。调试文档 Page.reload 后同一 PID，getDataDir 与 getCacheDir 各一次，无 runCallback 错误。每次额外调用快照，首启、重载、横屏、热回的 generation 为 2、4、6、9，各 12 条。
- `adb shell cmd uimode night yes`、`adb shell wm user-rotation lock 1` 后恢复 0。[深色](../evidence/review/dark.png)与[横屏弹层](../evidence/review/wide.png)系统栏同色，412×818 与 818×388 CSS px 无水平溢出。三次 `adb shell input keyevent KEYCODE_BACK` 依次回设备页、首页、QuickstepLauncher。首页滚动前后均为 153.52 px。
- `adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n com.yezi.mobile.debug/com.yezi.mobile.MainActivity` 返回 HOT。Home 后 `adb shell am kill com.yezi.mobile.debug` 再启返回 COLD，[PID 3304](../evidence/review/reopen.png) 离线仍有 12 条，数据库 inode 未变。原页面无输入框，调试文档临时插入输入框。模拟器默认隐藏软键盘，打开 show_ime_with_hard_keyboard 后[实际键盘](../evidence/review/keyboard.png)使视口高 818→523，滚动区 706→411，导航位于键盘上方，已还原设置。设备失败降级见 02-03。
- 独立验证开发入口时，移除本轮测试包，`adb reverse tcp:1421 tcp:1421`，在 apps/mobile 运行 `pnpm exec tauri android dev --host 127.0.0.1`。自动安装启动，PID 3880 加载 /@vite/client 和 /src/main.tsx，实读 12 条和 16 / x86_64。Vite 提示 WebSocket 直连回退，未验热更新。已停止 dev、移除转发并关闭 AVD。
- Python 3.13、Playwright 1.56、Chromium 141.0.7390.37。桌面 `2e396416` 的 `pnpm --dir apps/tauri build:demo` 与最终 APK 构建的移动 dist，执行 `python apps/mobile/tests/render.py <DEMO_OUT_DIR> <截图目录>`，固定响应且拦截外网。目视对照 1280×860 [Tauri 浅色](../evidence/browser/tauri-light.png)和[深色](../evidence/browser/tauri-dark.png)，两张重渲染哈希与原图一致。移动 390×844 [浅色](../evidence/review/mobile-light.png)和[深色](../evidence/review/mobile-dark.png)复用新芽、标题角标、图标内衬、灰阶和圆角。[320×568 离线](../evidence/review/mobile-offline.png)与[844×390 横屏](../evidence/review/mobile-landscape.png)滚动区和底部导航分离，触控目标至少 44 CSS px。重试、离线转在线、弹层返回和滚动保留通过。
- `adb devices -l` 启动前和关机后为空。ARM64 真机安装、系统读数、冷启、旋转、前后台与回收重开待设备，另未跑原厂 API 24 WebView、真实低内存压力或外网 TLS。按[移动壳指南](../../../docs/guides/android-shell.md)在独立 ARM64 测试机补验。
