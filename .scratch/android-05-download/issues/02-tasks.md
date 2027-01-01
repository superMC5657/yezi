# Android 05-02 · 管理私有文件与下载尝试

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-01](01-transfer.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核取消、重试与任务隔离。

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

### 2027-01-01 · 两轮复验

固定基线 `52080d1a`，交付 `0e78be26`，修复 `f8a5e2cb`、`56716e48`，最终测试对象 `56716e48`。[工具链、失败记录及完整命令](../evidence/review/README.md) · [宿主回执](../evidence/review/host.txt) · [设备回执](../evidence/review/emulator/README.md)。

- 通过。Rust 1.101.0，`cargo test --locked --offline --workspace --no-fail-fast` 中 apk_download 常规 6 项、移动下载 IPC 1 项通过。修前旧启动能重入、同次取消能盖掉摘要不符，两项回归均先失败。现在核心原子核对同项目的 `previousAttemptId`，拒绝旧前序和重放，摘要不符仅可覆盖同一次取消。过期、换仓、任意路径和网址均被拒绝。
- `python apps/mobile/tests/https_download.py` 的 7 次受控传输通过。核验中取消立即重试，迟到回执无法交付，同长度替换或换 Release 后拒绝完成。另测 StorageFull 注入、真实只读文件和只读 SQLite，未填满设备磁盘。
- Android 16 API 36 x86_64 隔离模拟器，adb 37。下载中带合法标识和额外外层 path 的取消被拒，字节从 999,424 增至 1,179,648。正常触控取消后目录为空。重试只留 transfer.part，后台回收 PID 2398 → 2716 后原尝试恢复中断并清理，无自动重启。未执行系统安装或后台服务。
- 模拟器另验迟到结果。旧下载 5e1c…6099 的进度为 557,056 字节，暂停响应期间取消并立即重试，121.5 ms 收到回执。新尝试 c4be…f7a7 核验通过，带旧前序的启动被拒。旧响应恢复后任务未变，私有目录只剩新尝试的 complete.apk，实测 SHA-256 与样本一致。[记录](../evidence/review/emulator/lifecycle.txt)。
