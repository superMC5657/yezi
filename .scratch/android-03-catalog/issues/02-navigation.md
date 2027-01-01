# Android 03-02 · 实现移动导航与发现页

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [03-01](01-queries.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核主导航、搜索返回与滚动位置。

## 交付

实现首页、发现、我的三个入口以及搜索、分类、返回恢复与读屏标签。接入共享布局配置、列表和计数规则。

## 验收

- [x] 旧搜索迟到不覆盖新结果。返回保留关键词、筛选和滚动位置。
- [x] 窄屏、横屏、大字号和深色模式下操作可达，无占位插件入口。

## Comments

### 2027-01-01 · 导航与发现通过

基线 `db393e25`，被测 `45150aea`，浏览器脚本 `9471e4ec`。Windows x64、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Tauri CLI 2.11.4、OpenJDK 24.0.2、NDK r29。[构建、步骤与截图](../evidence/README.md)。

- `pnpm --dir apps/mobile check` 通过类型检查与 21 项测试，含旧搜索迟到、页码、分类与平台交集、空值和失败、焦点与滚动恢复。仅显示首页、发现、我的，保留广场顺序。未开放插件、下载或安装。
- apps/mobile 执行 `pnpm exec tauri android build --debug --apk --target x86_64`。隔离 Yezi03 Android 16 API 36、WebView 133、adb 37.0.0。首轮热切字号后系统返回意外退出，最终包 `adb install -r <apk>` 后 PID 3786 就地切 1.0→1.5→1.0，[平台弹层](../evidence/emulator/platform.png)返回[空选择](../evidence/emulator/noPlatform.png)，清除可用。深色、横竖屏、[真实键盘](../evidence/emulator/keyboard.png)与[条件恢复](../evidence/emulator/restored.png)通过。Kazumi 详情前后列表位置均为 449.905 CSS px。[读屏树](../evidence/emulator/accessibility.txt)有搜索、标题和收藏动作，弹层打开时背景控件退出可访问性树。
- Python 3.13、Playwright 1.56、Chromium 141。`pnpm --dir apps/tauri build:demo`、`pnpm --dir apps/mobile build`、`python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-03-catalog/evidence/browser` 通过。修正动画中间帧和 inert 检查后，目视对照 Tauri 深浅色及 320×568、390×844、844×390 的移动布局、触控目标和空态。固定响应截图与 APK 分开保存。
- 未连接 ARM64 真机，未跑真机及最低 API 24。AOSP 镜像未装 TalkBack，验证的是 WebView 可访问性树和实际触控，未验证语音播报。

### 2027-01-01 · 导航、弹层及重建复验通过

固定基线 `db393e25`，修复 `d4a46ea5` 与 `692642f5`。Windows x64、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Tauri CLI 2.11.4、OpenJDK 24.0.2、NDK r29、adb 37.0.0。[设备与浏览器分列证据](../evidence/review/README.md)。

- `pnpm --dir apps/mobile check` 类型检查和 36 测试通过，含慢搜索、排序变化、重载后迟到的前缀、图标换源、种子重入和焦点恢复。d4a46ea5 重载平台弹层后[读屏树为空](../evidence/review/emulator/before-fix.txt)，重建两种弹层的测试均失败。692642f5 把弹层移出 inert 背景，两项通过。
- 在 apps/mobile 执行 `pnpm exec tauri android build --debug --apk --target x86_64`，安装到只读覆盖层 Yezi03 Android 16 / WebView 133。PID 2753 验证设备说明、系统返回、[大字号平台弹层](../evidence/review/emulator/large.png)重载和[读屏树](../evidence/review/emulator/platform.txt)，取消 Android 回到[空平台](../evidence/review/emulator/none.png)。加载两页后打开 ZeroClaw、Page.reload、系统返回，前后均 40 条且滚动 801.905 CSS px，[深色横屏](../evidence/review/emulator/wide.png)保持。PID 3176 分类弹层重载后搜索 LocalSend，[键盘避让](../evidence/review/emulator/keyboard.png)与[详情重建后返回](../evidence/review/emulator/search.png)通过。
- Python 3.13 / Playwright 1.56 / Chromium 141 执行 `python apps/mobile/tests/render.py <demo> <截图目录>`。对照 Tauri 深浅色实图，320×568、390×844 和 844×390 移动视口通过。固定控件上下界、列表滚动可达、44 CSS px 触控、实际本地条目均有断言。ARM64 真机受阻，未跑最低 API 24 或 TalkBack 语音，读屏证据限可访问性树。
