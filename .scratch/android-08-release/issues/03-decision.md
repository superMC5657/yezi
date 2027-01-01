# Android 08-03 · 形成发布候选验收结论

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [08-02](02-matrix.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核原有发布限制及未跑项。

## 交付

按 01–08 的证据汇总可用功能、目标平台、限制与阻断项。复核候选渠道要求和撤回方案。

## 验收

- [x] 逐项链接证据，区分测试包、正式签名候选包和已发布版本。未跑或受阻不得记为通过。
- [x] 记录能否进入发布评审、未解决问题和复测入口。该单不执行对外发布。

## Comments

### 2027-01-01 · 结论已形成，禁止据此对外分发

`dev-android` 起点 `474ae06e`，测试包 `b439997f55b596758563636fde95dc982b2da6a5`，R8 保留规则与检查 `bb813f4a`、`4916265d`。Windows 10 x64、Rust 1.101.0、Tauri CLI 2.11.4、OpenJDK 24.0.2、adb 37。详见[01–08 逐项证据、渠道核对、复测入口与撤回办法](../evidence/decision.md)。

- `git diff --exit-code 474ae06e HEAD` 按[验收索引](../evidence/README.md)限定路径为空。`apksigner verify --verbose --print-certs` 与 `check_apk.py` 通过。两个模拟器实测系统升级，受管应用另走隔离 HTTPS 回放。旧 WebView 无法浏览，ARM64 无获准真机，签名和渠道归属未定。未验证平台和失败项见[矩阵](02-matrix.md)。
- **不进入正式发布评审**。仅留本地测试文件，可继续后续开发。无正式签名候选或已发布版本。已查 Tauri 打包、Android 签名、地区验证和 Play 权限政策，无控制台操作、上传、发布或推送。未实施后续阶段。

### 2027-01-01 · 08 复验结论，继续阻止正式发布

基线 `474ae06e`，交付 `df3d7424`，产品 `3cfbed36`，检查器 `5c5b2179`。Windows x64、Rust 1.101.0、Tauri CLI 2.11.4、JDK 24.0.2、adb 37。见[两批签名、设备结果、未跑项与 09–22 复测入口](../evidence/review/README.md)和[发布决定与撤回方案](../evidence/decision.md)。

- `apksigner verify --verbose --print-certs` 通过。原 `git diff --exit-code` 空差异限定 df3d7424。终点 3cfbed36 包含共享 gutter-min 及其测试，原宽范围命令返回 1，限定工作流、两桌面后端、核心、配置、脚本和锁文件返回 0。发布脚本 16/16、CI 计划 7/7。
- 复核官方打包、签名、地区验证及安装权限政策。两批均为测试包，无正式签名候选或已发布版本。真机、渠道、签名归属及原样包联网全链仍待验，旧 WebView 不可浏览。不进入发布评审。无真实提交、发布或推送，未进入下一阶段。
