# Android 09-01 · 外观、语言与偏好持久化

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [08-03](../../android-08-release/issues/03-decision.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核外观、语言和设置锚点。

## 交付

接入深色、浅色、跟随系统、中英文、字号和界面缩放。复用可共享的文案键，处理系统字体缩放、返回焦点与读屏标签。

桌面行为参照 `get_runtime_config`、`get_settings`、`ui_prefs_get`、`ui_prefs_set`、`save_setting`。

## 验收

- [x] 快速切换后最后一次确认值跨重启保留。模拟较早写入失败，不能回滚较新的成功值。
- [x] 大字号、窄屏和横屏下主操作可见，布局与计数规则沿用仓库约定。

## Comments

### 2027-01-01 · 开发验收

通过。基线 6f2ce716，核心与移动壳 538bc337，定位修正 bd7b1f68。Windows x64、Rust 1.101.0、pnpm 10.33.0、Tauri CLI 2.11.4、JDK 24、NDK 29。完整提交、APK 摘要和复跑环境见[验收记录](../evidence/README.md)。

- Tauri AppearanceSection 与 GPUI AppStore 进入 settings 门面。移动启动快照从同一设置表取可选值和默认值，独立保存分组位置。隔离 `cargo test --locked --offline --workspace -- --skip test_proxy_ping` 2930 通过，见[设置白名单及重开](../evidence/rust.txt)。失败按键恢复，旧写入与导入前回执不可覆盖新选择。`pnpm --dir apps/mobile check` [157/157](../evidence/mobile.txt)，含外观 5、语言 5。桌面设置、布局、计数和 IPC 定向 184/184。
- `python -B apps/mobile/tests/render.py <demo> <输出> --settings`，Chromium 141，挂起同步后切主题和语言，两层返回恢复焦点。[窄屏](../evidence/browser/mobile-narrow.png)、[横屏选择](../evidence/browser/mobile-wide-dialog.png)及[英文发现](../evidence/browser/mobile-discover-en.png)在舒适字号和 150% 下可滚动操作。修复旧安装弹窗的窄屏裁切及网络组过早定位。
- API 24 / WebView 113 切深色与英语，杀进程[重开](../evidence/device/24-restored.png)生效。API 36 / WebView 133 调系统字号 1.4、应用 125% 并旋转，最终包[恢复网络组](../evidence/device/36-anchor.png)。ARM64 真机受阻，未跑 TalkBack 语音，读屏名称和焦点用自动化验证。

### 2027-01-01 · 两轮评审复验

基线 6f2ce716，开发交付 abf2e30b，修复 77a45c71、f5d4f6e1。Windows x64、Rust 1.101.0、pnpm 10.33.0、Tauri CLI 2.11.4、JDK 24.0.2、NDK 29、adb 37。详见[固定提交、两轴发现、命令和未跑项](../evidence/review/README.md)。

- 隔离验收通过。开发包 API 24 运行中[跟随系统失败](../evidence/review/device/24-before.png)，冷开才刷新。最终包同进程 4275 [浅](../evidence/review/device/24-follow-day.png) → [深](../evidence/review/device/24-follow-night.png) → [浅](../evidence/review/device/24-follow-back-day.png)通过，22 张图 44 个采样点正确。手动切换中英文与深浅色，回收重开保持[英文深色](../evidence/review/device/24-restored-settings.png)。API 36 系统字号 1.4、150% 缩放下[横屏弹窗](../evidence/review/device/36-final-wide-choice2.png)可滚动，重启恢复网络分组。
- `pnpm --dir apps/mobile check` [170/170](../evidence/review/mobile.txt)，含旧写入失败、导入回读交错、页面挂起恢复及焦点。桌面设置等 184/184。`python -B apps/mobile/tests/render.py <demo> <输出> --settings` 对照 Tauri，检查[窄屏](../evidence/review/browser/mobile-narrow-network.png)、宽屏和主题。ARM64 真机受阻，TalkBack 语音未跑，导入只用固定事件。
