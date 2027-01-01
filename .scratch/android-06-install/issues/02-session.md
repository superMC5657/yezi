# Android 06-02 · 提交受控系统安装会话

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [06-01](01-consent.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核系统确认与重复提交保护。

## 交付

由核心复核任务和提交内容，Kotlin 执行系统会话写入与提交。持久化任务、尝试和会话关联，校验回调来源及目标。

桌面行为参照 `install_app` 的发布凭据复核和并发互斥。Android 以系统会话结果为准，不调用桌面安装引擎。

## 验收

- [x] 同包并发只产生一个有效会话。系统等待确认时不会写入成功。
- [x] 复核后文件被替换、写入失败、用户取消和无关回调均不会误装或误记。

## Comments

### 2027-01-01 · 会话互斥与提交通过

固定基线 `7ac3a03e`，被测 `21c12e4b55a173804b1915d02381b367c8308b7c`。Rust/Cargo 1.101.0、Tauri 2.13.0、JDK 24.0.2、Gradle 8.14.3、Kotlin 2.3.10、SDK 36。桌面 Tauri 与 GPUI 均经 `installer().install_app_attempt`，移动端另经核心 `start_apk_install` 复用 05 的 `recheck_apk`。[入口与命令](../evidence/README.md)。

- `cargo test --locked --offline --workspace --no-fail-fast` 共 2,897 通过、0 失败、59 默认忽略。含核心安装 7、跨项目同包 DB 1、移动安装桥 4 与架构守卫 29。`python -B apps/mobile/tests/https_download.py` 和 `python -B scripts/test-offline-https-manual-archive.py` 各补跑 1 项通过。双桌面默认构建、fmt、Clippy 均通过。[宿主回执](../evidence/host.txt)。
- Android 工程 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` 7 项通过，含复核后替换、截断、增长、模拟写失败、无关会话/包名与终态重复投递。核心另测发布凭据变化、绑定落盘失败、提交失联与权限收回。
- Android 16 x86_64 隔离模拟器双击仅建立 403326853，[等待系统](../evidence/emulator/final-system.png)时 active=1、installed=0，系统[取消](../evidence/emulator/final-cancel.png)后均为 0。[回执与文件散列](../evidence/emulator/consent.txt)。仅在自有样本操作。未实际填满磁盘、制造设备策略或开发者验证拒绝，按固定错误覆盖。ARM64 仅编译与静态检查。

### 2027-01-01 · 两轮复验 · 通过，限受控环境

基线 `7ac3a03e`，交付 `792a2d86`，修复 `a12d7236`、`ef23c43e`。最终测试对象 `ef23c43e6a06a920ac29239ffb53943d1f11b27b`。[工具链、失败记录与命令](../evidence/review/README.md) · [宿主回执](../evidence/review/host.txt) · [设备步骤与日志](../evidence/review/emulator/README.md)。

- Rust/Cargo 1.101.0。`cargo test --locked --offline --workspace --no-fail-fast` 2,899 通过，0 失败，59 默认忽略，含安装核心 9、跨项目同包 DB 1、安装桥 4、架构守卫 29。首轮修前 6 项因提交过早断言失败，现已通过。另跑移动与桌面回环 HTTPS、跨发布仓夹具。双桌面默认构建、fmt、Clippy 通过，Tauri 前端 2,592 通过。
- OpenJDK 24.0.2、Gradle 8.14.3、Kotlin 2.3.10。`./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` 9 项通过。覆盖实际写入流长度和摘要、替换、截断、增长、写入异常、错误会话与包名、重复和迟到回调。两个回执句柄交错用例另跑 100 次全部通过。[回执](../evidence/review/build.txt)。
- adb 37、API 36 模拟器。连续触控仅一条[系统会话](../evidence/review/emulator/final-system.png) 2057104804，等待时 active=1、installed=0，[取消后](../evidence/review/emulator/final-cancel.png)两者为 0。异签同名样本会话 35527395 冲突，未覆盖原包。未制造物理满盘、企业策略或开发者验证拒绝，错误分类使用固定输入。无 ARM64 真机。
