# Android 08-02 · 完成设备、隐私与桌面矩阵

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [08-01](01-candidate.md)

## 交付

按 08 矩阵测试同一候选文件，记录设备、API、文件摘要、性能结果及回归。核对实际包内资源、合并权限、日志和网络。

## 验收

- [ ] 真机覆盖完整安装升级链及取消、拒绝、进程回收。最低与目标系统版本有独立结果。
- [x] 对比 03 同设备基线，复跑 01 双壳检查。未验证平台或新失败明确列出。

## Comments

### 2027-01-01 · 模拟器与双桌面回归完成，真机受阻

起点 `474ae06e`，原样测试 APK `b439997f55b596758563636fde95dc982b2da6a5`，检查器 `4916265d`。Windows x64、adb 37、Emulator 36.4.9、OpenJDK 24.0.2、NDK r29、Rust 1.101.0、pnpm 10.33.0、Python 3.13。[矩阵与全部入口](../evidence/README.md)。同一份双 ABI #4005 的 SHA-256 为 `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242`。

- [API 24](../evidence/api24.md) 复现 Jackson 启动崩溃与关闭未知来源后会话待定，分别增加 API 判断和提交前授权检查。WebView 113 通过，原厂 52 可见更新提示但不能浏览。[API 36](../evidence/device/README.md) WebView 133 通过。`adb shell am start -W`、input、pm path、sha256sum、缓存与回收复核见各自记录。[受管回放](../evidence/managed/README.md)覆盖真实系统安装、检查、取消、重试、升级和卸载。回放使用独立身份，未对原样包提供临时证书或样本。
- `python -B apps/mobile/tests/test_check_apk.py` 7/7，四 APK 检查通过。[静态检查和宿主](../evidence/audit.md)、[日志](../evidence/device/logs.txt)及[请求](../evidence/managed/network.txt)。`pnpm --dir apps/mobile check` 修正用例过早点击后连续三次 132/132，`testUniversalDebugUnitTest` 两配置各 13/13，`render.py` 五组通过。
- [03 同机性能](../evidence/perf/README.md)重新运行 baseline.py。原包与双 ABI #4005 的首内容中位数 3070 / 2969 ms，卡顿 13.18% / 13.40%，P95 48 / 40 ms，PSS 110150 / 111323 KB。独立 Release 回放 5 次下载目录恒为 4132 KiB。[01 双桌面回归](../evidence/desktop.md) Windows 工作区 2921 通过、59 默认忽略、0 失败，另补 11 项。未跑 Linux、macOS、真机、线上链路或正式渠道。
