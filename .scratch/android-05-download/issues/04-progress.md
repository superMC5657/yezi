# Android 05-04 · 呈现进度和核验结论

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-03](03-inspect.md)

## 交付

在详情与任务视图连接快照和进度，展示重试、取消、文件来源及校验状态，准备后续安装确认所需的任务标识。

## 验收

- [x] 切页、旋转、进程回收后状态可恢复，晚到旧进度不覆盖终态。
- [x] 摘要不符删除文件，未提供摘要明确显示未校验，不显示安装成功或调用系统安装器。

## Comments

### 2027-01-01 · 界面与跨生命周期恢复通过

基线 `52080d1a`，被测 `6c59317b`。Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Python 3.13、Chromium 141、Android 16 x86_64 WebView 133。[完整命令与截图](../evidence/README.md)。

- `pnpm --dir apps/mobile check` 类型检查和 68 项通过，含下载 18 项。旧进度、迟到启动回执、快照失败与恢复、重试、切页、旧选择和缺包名均覆盖。`python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-05-download/evidence/browser --downloads` 通过。目视对照 [Tauri 浅色](../evidence/browser/tauri-light.png)、[深色](../evidence/browser/tauri-dark.png)与[手机进度](../evidence/browser/mobile-progress.png)、[大字号](../evidence/browser/mobile-large.png)。浏览器为固定 IPC。
- 模拟器真实触控与[受控 HTTPS](../evidence/emulator/https.txt)覆盖[详情](../evidence/emulator/progress.png)、[取消](../evidence/emulator/cancelled.png)、[切页](../evidence/emulator/task.png)、[横屏](../evidence/emulator/landscape.png)、[后台热返回](../evidence/emulator/background.png)、[回收后重开](../evidence/emulator/restored.png)。同一次尝试跨页和旋转保持。摘要不符[显示删除](../evidence/emulator/mismatch.png)且目录为空。缺摘要[明确未校验](../evidence/emulator/unverified.png)，没有安装入口或成功提示。
- 未注入证书的 x86_64 调试包另验[任务恢复](../evidence/emulator/production.png)、[深色说明](../evidence/emulator/info.png)与[系统返回](../evidence/emulator/back.png)。设备仅 emulator-5578，未跑 ARM64 真机、TalkBack 语音或候选安装。
