# Android 03-03 · 打通详情和离线收藏

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [03-02](02-navigation.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核详情主操作与离线收藏。

## 交付

展示源码、发布仓、版本和说明。按规范项目身份写入本地收藏，在我的页面恢复，处理失败回滚和重复点击。

## 验收

- [x] LocalSend 在收藏后离线重开可见，取消收藏后重启不再出现在收藏页。无缓存详情给出本地概要。
- [x] 覆盖切换项目后旧详情迟到、写库失败和无发布版。记录本机首屏、滚动、内存与包大小基线供 08 对比。

## Comments

### 2027-01-01 · 详情、离线收藏与模拟器基线通过

基线 `db393e25`，被测 `45150aea`，夹具与采样脚本 `9471e4ec`。Windows x64、Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri 2.13.0、OpenJDK 24.0.2、NDK 29.0.14206865、Build Tools 36.0.0、adb 37.0.0。[包摘要与采样记录](../evidence/README.md)。

- `cargo test --locked -p yezi-core --lib browse_detail` 5 过，`cargo test --locked -p yezi-mobile --lib` 13 过，`pnpm --dir apps/mobile check` 21 过。覆盖跨仓、同仓 404 与确认空发布、仅桌面构建、声明 Android 无 APK、过期缓存、超时、详情迟到、图标缺失、只读库写入失败、重复点击和持久化。收藏默认只读本地，显式刷新一次后旋转不会重复强制请求。
- Android 16 x86_64 Yezi03 全程飞行模式。内置目录搜索 LocalSend，[详情](../evidence/emulator/detail.png)来自隔离调试包 [SQLite 固定样本](../evidence/emulator/cache.sql)。PID 3786 点击[收藏](../evidence/emulator/saved.png)，数据库为 localsend/localsend。Home 后 `adb shell am kill com.yezi.mobile.debug`，冷开 PID 4252，从[我的](../evidence/emulator/mine.png)进入[缓存详情](../evidence/emulator/reopened.png)。取消后库内 0 条，再次回收冷开 PID 4394 [仍为空](../evidence/emulator/empty.png)。未缓存的 [RustDesk](../evidence/emulator/summary.png)仍有概要。强制重验断网保留旧版本并标过期，APK 状态未知。设备未联网请求真实 GitHub，HTTP 写透由核心回环测试验证。
- `pnpm exec tauri android build --debug --apk --target aarch64` 和 x86_64 串行通过，`python tests/check_apk.py <apk> <ABI>`、apksigner、zipalign 通过。无 ARM64 设备，真机安装和性能受阻。
- 同一模拟器 `pnpm exec tauri android build --apk --target x86_64`，临时签名后新装，`python .scratch/android-03-catalog/evidence/baseline.py <apk> <输出目录>`。Release 21,553,373 字节。三轮中位数为首条本地内容采样 3,052 ms（含截屏传输），滚动卡顿 15.81%、P95 48 ms、主进程 PSS 110,683 KB。08 同条件对照，真机另测。未跑重复下载磁盘占用、正式签名和升级，均超出浏览阶段。

### 2027-01-01 · 离线闭环和同设备性能复验通过

基线 `db393e25`，修复 `d4a46ea5`、`692642f5`。Windows x64、Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri 2.13.0、JDK 24.0.2、NDK r29、Build Tools 36.0.0。[完整提交、包摘要、实图和原始采样](../evidence/review/README.md)。

- `cargo test --locked --workspace` 通过，含移动 Rust 14 项和核心详情 6 项。`pnpm --dir apps/mobile check` 36 过。修前复现手动刷新旋转后吞回执、换仓后混用旧版及新快照读取失败时接受旧仓响应。修后覆盖同仓延迟成功和失败、换仓或来源无法核实、切换项目、收藏重复操作和写库失败。
- Android 16 Yezi03 飞行模式，沿用隔离调试包 LocalSend 固定发布与空收藏。PID 3176 点[收藏](../evidence/review/emulator/saved.png)，SQLite 只读查询为 localsend/localsend。Home、`adb shell am kill com.yezi.mobile.debug`、确认进程消失、am start -W 冷开 PID 3438，从[我的](../evidence/review/emulator/mine.png)进入[缓存详情](../evidence/review/emulator/reopen.png)并取消。再回收冷开 PID 3605 [列表为空](../evidence/review/emulator/empty.png)，数据库 0 条。[RustDesk 无缓存](../evidence/review/emulator/uncached.png)仍有概要。强制离线重验保留同源历史发布并标过期，APK 状态未知。
- 双 ABI 调试包构建、check_apk.py、签名和对齐校验通过。x86_64 安装通过，未连接 ARM64 真机。临时测试签名的 x86_64 Release 在同一 AVD 隔离层新装，`python .scratch/android-03-catalog/evidence/baseline.py <apk> <新目录>` 三轮中位数为首内容 3,044 ms、滚动卡顿 10.41%、P95 42 ms、PSS 110,181 KB，包 21,557,471 字节。保留原始基线供 08 比对。未跑真机性能、真实低内存压力、外网、下载磁盘、正式签名或升级。
