# Android 05-02 · 管理私有文件与下载尝试

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-01](01-transfer.md)

## 交付

核心按已确认目标创建任务，隔离临时文件与完成文件。实现快照、取消、重试、清理和进程恢复，限制前端参数范围。

## 验收

- [x] 空间不足、写失败、取消与新尝试并发时不遗留可安装残片。
- [x] 换仓、过期凭据、前端提供的任意路径或 URL 均不能触发下载。

## Comments

### 2027-01-01 · 私有目录、尝试与恢复通过

基线 `52080d1a`，被测 `6c59317b`。Rust 1.101.0、Tauri 2.13.0、adb 37.0.0、Android 16 x86_64 Yezi03 一次性覆盖层。[测试方法](../evidence/README.md) · [尝试与文件](../evidence/emulator/lifecycle.txt) · [IPC 回执](../evidence/emulator/snapshots.txt)。

- `cargo test --locked --offline --workspace --no-fail-fast` 中 apk_download 常规 4、壳边界 1 通过。验证过期、换仓、缺少摘要依据、任意路径或 URL、重放、旧回调、取消后立即重试、遗留半成品、只读 SQLite 和 StorageFull。实际只读文件写失败由 yezi-net 测试覆盖，未填满设备磁盘。另跑 `python apps/mobile/tests/https_download.py` 六次传输通过，检查途中换 Release 或替换文件会阻断完成。
- 真实 IPC 对外层路径、内层 URL、用网址代替 appId 和旧选择分别拒绝，零 APK 请求。触控取消后目录为空。再试时看到 transfer.part，Home 后 `adb shell am kill com.yezi.mobile.debug`，PID 3640 → 3929，同标识恢复[已中断](../evidence/emulator/interrupted.png)，清理目录且不重启下载。
- 未注入证书的调试包恢复成功后，改动隔离样本首字节并保留长度。重开后[失效且清理](../evidence/emulator/changed.png)，[断网重试](../evidence/emulator/offline.png)失败，目录仍为空。未跑真机或系统安装，未接后台服务。
