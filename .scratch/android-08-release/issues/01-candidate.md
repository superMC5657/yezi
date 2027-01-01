# Android 08-01 · 生成可复验候选包

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-03](../../android-07-updates/issues/03-upgrade.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核构建身份与证据对应。

## 交付

固定工具链和应用身份，独立构建 Android APK。核对包名、版本码、ABI、证书和摘要，记录签名材料来源类别，不记录私密内容。

## 验收

- [x] 同签名旧版可以覆盖升级并保留数据。缺少正式签名时明确标记测试包和未通过项。
- [x] 桌面标签、发布配置、更新清单不受影响。没有上传、标签推送或正式发布动作。

## Comments

### 2027-01-01 · 隔离测试包通过，正式签名受阻

起点 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8`。签名包源码 `b439997f55b596758563636fde95dc982b2da6a5`，打包复验 `bb813f4a`，检查器 `4916265d`。Windows x64、Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、OpenJDK 24.0.2、Kotlin 2.3.10、NDK r29、Build Tools 36.0.0。见[工具链、锁摘要与全部绝对路径](../evidence/candidate.md)和[命令输出](../evidence/build.txt)。

- `python -B apps/mobile/tests/build_candidate.py C:\Yezi08\final 4005` 通过。`com.yezi.mobile.test` 0.4.3，API 24–36，#4004 → #4005。仅用临时测试签名，证书 SHA-256 `bc2ac254ff500718402c91d65a9ba0d7b1f921183c3329665e020fd1e94fb23a`。`C:\Yezi08\final\arm64-4005.apk` 的 SHA-256 为 `037086bef35c3728fd931275504caabeee02d5009d54974e793b8b06b0eef614`。
- `C:\Yezi08\final\test-4005.apk` 为双 ABI 同文件，SHA-256 `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242`。`check_apk.py` 四包通过。`adb -s emulator-5584` 和 `adb -s emulator-5578` 分别在 [API 24](../evidence/api24.md) 与 [API 36](../evidence/device/README.md) 通过系统安装器覆盖升级并保留 LocalSend 收藏。只证明同源码、递增版本码的测试渠道升级。
- 未修复的 #4003 因 API 24 崩溃弃用。正式签名、渠道、ARM64 真机未就绪。`git diff --exit-code 474ae06e HEAD` 限定双桌面、发布流程、配置与锁文件结果为空。[发布入口复核](../evidence/desktop.md)。无上传、打标签、推送或发布。

### 2027-01-01 · 08 复验通过，仅限测试渠道

固定基线 `474ae06e`，原交付 `df3d7424`，产品 `3cfbed36`，检查器 `5c5b2179`。Windows x64、Rust 1.101.0、Tauri CLI 2.11.4、JDK 24.0.2、NDK r29、Build Tools 36.0.0。仓库根 `python -B apps/mobile/tests/build_candidate.py C:\Yezi08Review-df3d7424\rc 4007` 通过。[绝对路径、版本、锁文件与复验命令](../evidence/review/README.md)及[签名输出](../evidence/review/signatures.txt)。

- `com.yezi.mobile.test` 0.4.3，API 24–36，临时证书 SHA-256 `05c9e2f3c006f7c5373761945e8f261960a9304f27da2263559294b4389e49ca`。ARM64 单包 `arm64-4007.apk` 的 SHA-256 为 `ab7f9bdd59952f778e8e9bcb9bc0d0023485441af8612cb5e17f0dfba6e85d55`。模拟器同用双 ABI #4006 → #4007，系统升级后收藏保留。仅限同批配对。
- `python -B apps/mobile/tests/test_check_apk.py` 7/7。共享签名前身份与版本核对、各 ABI 库摘要、SDK 命令及对齐检查。最终 check_apk.py 独立复验新旧两批共 8 包通过。原双壳空差异命令的终点是 df3d7424。3cfbed36 仅扩展共享布局令牌与测试，桌面发布路径仍无差异。无正式签名或真机，无上传、推送、打标签或发布。
