# Android 03-03 · 打通详情和离线收藏

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [03-02](02-navigation.md)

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
