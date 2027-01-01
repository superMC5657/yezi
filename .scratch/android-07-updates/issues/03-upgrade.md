# Android 07-03 · 验证覆盖升级、打开和卸载

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-02](02-check.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核升级、打开及卸载确认。

## 交付

更新复用下载与安装会话，校验更高版本码和签名兼容性。打开、卸载交给系统，取消关联仅改本地记录。

## 验收

- [x] 同签名升级、同版本、降级、签名冲突和失败后重试均符合预期。
- [ ] 真机完成升级、打开、取消卸载和确认卸载。系统外变更后重新核对，收藏不受影响。

## Comments

### 2027-01-01 · 覆盖升级、打开和卸载在模拟器通过，真机受阻

固定基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`。被测实现 `0a4b7c917e2b3181ff64707bb79b42d5c9f82e47`。Rust 1.101.0、OpenJDK 24.0.2、Kotlin 2.3.10、NDK r29、Emulator 36.4.9、adb 37、Android 16 API 36 x86_64、WebView 133。[复验步骤](../evidence/emulator/README.md)与[构建检查](../evidence/build.txt)。

- `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib -- session::installs apk_download::` 31 项通过，1 项由 `python -B apps/mobile/tests/https_download.py` 单独补跑通过。覆盖旧回执、取消、重试、签名、版本码、来源变更、外部变更及取消关联保留收藏。首次旧请求错误分类未通过，修正前序标识复核后原用例通过。[宿主证据](../evidence/host.txt)。
- `python -B apps/mobile/tests/apk_samples.py <独立目录> --updates` 生成[五个自有包](../evidence/emulator/samples.txt)。`adb -s emulator-5578 shell input` 与 run-as 核对。06 在系统页回收进程后留下[成功回执](../evidence/emulator/recovery.txt)，07 覆盖调试壳恢复原会话 902140054 一次。系统取消 497953115 保留 #25，重试 878489566 [升级成功](../evidence/emulator/upgrade.txt)，同显示版本 2.5.0 升至 #26，散列一致。[启动画面](../evidence/emulator/07-open.png)。
- 同码、降级、异签、包名变体均[未新增会话](../evidence/emulator/rejections.txt)。首次异签夹具误带冲突摘要，隔离两种输入后四组重跑通过。[系统取消卸载、取消关联、手动关联、完成卸载、外部安装和移除](../evidence/emulator/package.txt)后收藏仍在。换仓另由核心及[横屏确认](../evidence/browser/mobile-landscape.png)验证。
- 真机验收保留未勾选。起止 `adb devices -l` 均无专用 ARM64 真机。ARM64 调试包仅构建、验签及静态检查。交接需在获准隔离真机复测首次安装、发现、取消、重试升级、打开、取消及完成卸载和前台重核。未发布、未推送。

### 2027-01-01 · 07-03 两轮复验，模拟器通过，真机受阻

基线 `1ef3c0d1`，交付 `ccb00915`，修复 `dda4e0bf`、`920eea82`。最终测试对象 `920eea82344fbd2b12f377c72dae4f4113c98a05`。Rust 1.101.0、Tauri CLI 2.11.4、Kotlin 2.3.10、NDK r29、adb 37、Android 16 API 36 x86_64。[完整命令与限制](../evidence/review/README.md)。

- `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib -- session::installs apk_download::` 41 通过，默认忽略的私有 HTTPS 用例由 `python -B apps/mobile/tests/https_download.py` 补跑通过。两轮回归覆盖复制期间发布失效、过期成功回执、受限重核、取消关联后新尝试和原授权不可复用。移动端安装相关 39 项通过。[宿主节选](../evidence/review/host.txt)。
- `python -B apps/mobile/tests/apk_samples.py <隔离目录> --updates` 自有测试包，`adb -s emulator-5578` 配合 input、run-as 和实测包摘要。06 进程回收后[恢复会话 2050188861](../evidence/review/emulator/recovery.txt)一次。系统取消 1218355047 保留 #25，重试 1593584798 [同名 2.5.0 升至 #26](../evidence/review/emulator/07-upgraded.png)，[打开自有应用](../evidence/review/emulator/07-open.png)。[同码、降级、异签与包名变体](../evidence/review/emulator/rejections.txt)均未新增会话。
- [取消卸载](../evidence/review/emulator/07-kept.png)、取消关联、从收藏手动关联、[确认移除](../evidence/review/emulator/07-removed.png)均保留收藏。[同一资产重下](../evidence/review/emulator/07-redownloaded.png)更换尝试 ID，未触发新安装。[设备步骤与记录](../evidence/review/emulator/README.md)。
- 真机验收继续留空。无获准 ARM64 真机，未跑 API 24–25，ARM64 调试包仅构建、验签及静态检查。08-01 直接依赖本工单，须交接真机完整链路与最低 API 复测。未生成候选或发布。
