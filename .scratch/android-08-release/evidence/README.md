# Android 08 · 首版验收索引

**仅限本地测试，正式发布受阻。** [复审与修复后测试包 #4006 → #4007](review/README.md) · [结论、渠道和撤回方案](decision.md) · [四份 APK 与证书](candidate.md) · [性能与磁盘](perf/README.md)

2027-01-01，Windows 10 x64。起点 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8`。按 [ADR-0037](../../../docs/adr/0037-unified-core-workspace-and-layered-crates.md) 从 [Tauri run](../../../apps/tauri/src-tauri/src/lib.rs)、[GPUI main](../../../apps/gpui/src/main.rs) 对照 CoreRuntime::prepare、bootstrap_prepared 和共享门面。桌面启动快照、搜索与安装保留各自入口，Android 只经 [移动会话](../../../apps/mobile/src-tauri/src/session.rs) 调核心。来源设置、系统事实和 JNI 兼容落在移动工程，未更改共享规则。`git diff --exit-code 474ae06e df3d7424 -- .github/workflows apps/gpui apps/tauri crates xtask config scripts Cargo.lock pnpm-lock.yaml` 退出 0。

| 检查 | 状态和复验入口 |
| --- | --- |
| ARM64 | [构建、签名、ELF 和 ABI](audit.md)通过。开始时 adb 无设备，期间只有受控 x86_64 模拟器。真机安装、升级、回收、受管应用和性能全部受阻 |
| API 24 | [Android 7](api24.md) 在 WebView 113 的同签升级、收藏保留及回放通过。原厂 WebView 52 无法浏览，API 24 系统深色切换未支持 |
| API 36 | [Android 16](device/README.md) 的系统覆盖升级、断网、设备信息、横屏、返回、清缓存和回收通过。与 API 24 测试同一个双 ABI 文件 |
| 受管包 | [API 36 回放](managed/README.md)与[API 24 回放](api24.md)包括真实系统安装器、自有样本和受控 HTTPS。未改候选不信任临时证书且不声明样本包，未对其执行外网下载或第三方安装 |
| 资源、授权、日志与网络 | [最终 APK、ACL、宿主与负例](audit.md)、[离线日志](device/logs.txt)、[固定响应请求](managed/network.txt)。无线上流量或真实账号结论 |
| 两个桌面壳 | [回归](desktop.md)通过，默认工作区 2921 通过，59 忽略，另补 11 项。Windows 两壳构建与发布入口可用，未打标签、生成正式发布物或联网验证更新 |

## 兼容修复和自动化

- #4003 在 API 24 首次构造 ObjectMapper 失败。`b439997f` 只改写 Jackson 2.15.3 的 ExceptionUtil.isFatal 里一处 [API 26 类型判断](https://developer.android.com/reference/java/lang/BootstrapMethodError)，Android 7 跳过不可用类型，其余异常分类不变。参见 [Jackson 上游说明](https://github.com/FasterXML/jackson-databind/issues/4653)。保留最低 API 24。WebView 52 显示[更新提示](api24/stock4005.png)，正常页面需要可运行前端模块的 WebView。
- 旧系统「未知来源」关闭时，系统取消可能留下已封存会话。增加 [API 24–25 全局设置](https://developer.android.com/reference/android/provider/Settings.Secure#INSTALL_NON_MARKET_APPS) 只读检查，关闭则不建会话。用户可选择打开安全设置，返回仍需重核并再次确认。API 26 起保留逐来源授权。先前已经封存且无明确回执的会话继续按待确认处理。
- `pnpm --dir apps/mobile check` 新增 API 24、25、26、36 授权作用域与返回后不自动提交测试。首轮 131/132，下载测试在按钮出现但首次快照尚未使其可用时点击，读取未发出的 mock 调用失败。两个用例改为等待可用再点，保留原断言。最终连续三轮均 132/132。应用业务无此测试等待逻辑。
- `apps/mobile/src-tauri/gen/android` 运行 `gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，Gradle 属性 yeziInstall 分别设 true、false。两轮均 InstallTransferTest 9、PackageAccessTest 4 通过，失败与错误 0。`bb813f4a` 的 R8 修复和新增 JNI 负例见[复验](candidate.md)。
- `pnpm --dir apps/tauri build:demo`，复制本轮 Tauri Android Release 构建的移动 dist 到独立 MOBILE_OUT_DIR，`python -B apps/mobile/tests/render.py <DEMO_OUT_DIR> <输出目录>` 分别无选项及 `--apk`、`--downloads`、`--installs`、`--updates`。Playwright Chromium 141.0.7390.37 拦截外网，五组退出 0，共 60 张。保留代表性截图。浏览器固定响应仅验界面，不证明设备安装。
- 目视对照 Tauri [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png) 与移动 [首页](browser/mobile-light.png)、[深色](browser/mobile-dark.png)、[详情](browser/mobile-detail.png)、[横屏](browser/mobile-landscape.png)。绿色新芽、标题层级、灰阶、图标内衬和圆角一致。移动底部导航与单列内容分开。[选包](browser/mobile-recommended.png)、[核验](browser/mobile-verified.png)、[安装确认](browser/mobile-confirm.png)、[管理](browser/mobile-manage.png)可读。对照 [Android 7 授权弹层](browser/mobile-permission.png) 与[设备实图](api24/next-closed.png)，全局影响和返回后需确认均可见，按钮无遮挡。
