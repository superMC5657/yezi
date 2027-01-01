# Android 06-03 · 恢复安装结果并验收真机

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [06-02](02-session.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核回执恢复和待核对状态。

## 交付

实现成功、取消、拒绝、冲突、失败及待确认的结果核对。启动和回前台恢复未完成的会话，终态重复投递只处理一次。

## 验收

- [x] 进程在系统确认页被回收后重开，不自动重新安装。旧会话不能覆盖新尝试。
- [ ] 真机用自有包演示从详情到系统安装、拒绝后重试及成功核对，保留可复验的结果记录。

## Comments

### 2027-01-01 · 恢复通过，真机受阻

固定基线 `7ac3a03e`，被测 `21c12e4b55a173804b1915d02381b367c8308b7c`。Rust 1.101.0、Python 3.13.0、adb 37.0.0、Emulator 36.4.9.0、Yezi03 只读覆盖层，Android 16 API 36 x86_64、WebView 133。[复验步骤与边界](../evidence/README.md)。

- `cargo test --locked --offline --workspace --no-fail-fast` 中安装恢复、旧会话、版本与签名不符、查询受限、取消、拒绝、冲突、空间不足及未完成创建恢复通过。[测试节选](../evidence/host.txt)。
- `adb -s emulator-5578 shell` 配合 input、run-as 与 dumpsys package。真实[冲突回执](../evidence/emulator/conflict.txt)无成功项，收回来源授权后系统重建应用，再授权返回仍需手动确认。[拒绝与重试](../evidence/emulator/revocation.txt)。另从[搜索](../evidence/emulator/journey-search.png)经详情、下载、[系统确认](../evidence/emulator/journey-system.png)到[成功](../evidence/emulator/journey-success.png)，自有包 org.yezi.fixture 2.5.0 #25 与实测摘要一致，[冷开](../evidence/emulator/journey-restart.png)仍一条。LocalSend 只用真实发布语料回放验证来源和选包，不安装。
- [系统确认页回收](../evidence/emulator/clean-reclaimed.png)叶子 PID 5880，系统成功后私有接收器 PID 6181 保存回执。原样安装版看不到测试包，显示[待确认](../evidence/emulator/clean-x86_64-tasks.png)，重新查询未重装。恢复可见性后同会话 1301378410 [只记一次](../evidence/emulator/clean-replay-mine.png)。[进程与持久化记录](../evidence/emulator/recovery.txt)。
- 开始和结束时 `adb devices -l` 均无设备，只有本轮启动的模拟器可用。缺少专用 ARM64 真机，真机验收保留未勾选。交接时需在授权隔离真机复测初次授权、拒绝后重试、系统取消、进程回收、成功与冷开。未做升级、发布或后续阶段。

### 2027-01-01 · 两轮复验 · 模拟器通过，真机受阻

基线 `7ac3a03e`，交付 `792a2d86`，修复 `a12d7236`、`ef23c43e`。最终测试对象 `ef23c43e6a06a920ac29239ffb53943d1f11b27b`。[工具链、失败记录与命令](../evidence/review/README.md) · [宿主回执](../evidence/review/host.txt) · [设备步骤与日志](../evidence/review/emulator/README.md)。

- Rust 1.101.0、Kotlin 2.3.10。工作区 `cargo test --locked --offline --workspace --no-fail-fast` 及 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` 通过。覆盖恢复、旧尝试、安装拒绝与失败分类、重复回执、可见性不足、版本和签名不符。API 24–25 无封存信息的中断窗口只做 JVM 固定输入验证。
- Android 16、API 36 x86_64、WebView 133、adb 37。`adb -s emulator-5578 shell` 配合真实触控、run-as、包信息和数据库核对。系统页回收 PID 3279，接收器 PID 3607 保存会话 972698339 成功回执。切换同签名调试壳，浏览版不消费回执，安装版查询受限时[待确认](../evidence/review/emulator/clean-x86_64-tasks.png)，手动查询未重装。恢复可见性后[我的应用](../evidence/review/emulator/clean-replay-mine.png)只有一条 2.5.0 #25。仅安装自有样本，LocalSend 只回放发布语料核对来源与选包。
- 独立深色流程从[搜索](../evidence/review/emulator/journey-search.png)、[详情](../evidence/review/emulator/journey-detail.png)到[确认](../evidence/review/emulator/journey-confirm.png)、[系统页](../evidence/review/emulator/journey-system.png)与[成功](../evidence/review/emulator/journey-success.png)。会话 1044412683 在 PID 4370 自动核对，已装 base.apk 与候选 SHA-256 一致。[冷开](../evidence/review/emulator/journey-restart.png) PID 4826，离线详情返回后仍仅一条成功记录。[完整回执](../evidence/review/emulator/journey.txt)。
- 真机验收保留未勾选。初始 `adb devices -l` 为空，本次授权限隔离模拟器。ARM64 只做编译、签名和静态检查。后续需在专用获准真机以自有样本复验初次授权、拒绝重试、取消、成功、进程回收和冷开。未进入 07。
