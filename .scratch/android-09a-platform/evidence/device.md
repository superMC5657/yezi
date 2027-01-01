# Android 09A · 两个渠道与系统操作

[宿主与桌面结果](README.md) · [原样包观测](observations.txt) · [回放命令和回执](journey.txt) · [设备截图](screens.md)

## 文件与身份

开发前 `4e49d3cdb2792dacbb3608b300fb54d52fd52069`，产品 `12039b9d4c5a280038bc1d83b4f93c880c93bfed`。文件根目录 C:/Yezi09A。均为私有隔离测试，叶子测试 com.yezi.mobile.debug 0.4.3 #4003，v2 签名证书 SHA-256 `fc698b08b55a20fc2fd0ff56411f968b0d2b6fde4114dd96bcef4f54e8d0ad5f`。新建 ANDROID_USER_HOME，不使用个人签名。

| APK | SHA-256 | ABI 与设备 |
| --- | --- | --- |
| 09.apk | d6b75addb47e2dfa5ef62d98c97eed85af2840958d79ddf20b983c2c4740b2a7 | 基线安装版 x86_64，5596 |
| [product-install.apk](install.txt) | 8e911971e72888d950a885254d8da2faff6f2928b937b626197dfab6983d04c1 | 原样安装版 arm64-v8a、x86_64，5596 和 5580 |
| [product-browse.apk](browse.txt) | 6a1acf6be79e3dacfbeff73d9795e4b5d4084a602b08b1be696c5503013dfbbe | 原样浏览版 arm64-v8a、x86_64，5596 和 5580 |
| replay-install.apk | 46aa06d99f7650486ae32197c3f9ab3ab6a1653a2bc223b3fab8bfc95457554d | 固定响应安装版 x86_64，5580 |
| replay-browse.apk | 0e06cdf34b665f0dd10f00e24f24bd42e9412c54c71b6aed94e3c3e1e4295e30 | 固定响应浏览版 x86_64，5596 首次回放失败，5580 通过 |
| grant/revoke.apk | d35d6605ce9ab3591084418cfdcfa69d419ef50b0ce248773a9cc7022744398b | 同签名文档测试工具 org.yezi.test09a，5596 |

**构建与检查**　OpenJDK 24.0.2，Gradle 8.14.3，NDK 29.0.14206865，Build Tools 36.0.0，最低 24、目标 36。产品目录由 git archive 从上述产品提交提取。按[构建指南](../../../docs/guides/android-shell.md)串行构建，应用专用 CARGO_TARGET_DIR，先 true，后 false，两次之间原生工程执行 `./gradlew.bat --offline :app:clean`。两个包各自完成以下步骤后才开始下一版，保留 product-install-acl、product-browse-acl。原生工程另执行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，18 项通过，含 API 24–25 与 26 授权方式分界。JDK 原生访问、Gradle 弃用和 Tauri Kotlin 警告未阻断打包。

~~~powershell
# 在产品副本 apps/mobile 中执行
$env:ORG_GRADLE_PROJECT_yeziInstall = "true" # 下一次改为 false
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
$apk = "src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
$channel = if ($env:ORG_GRADLE_PROJECT_yeziInstall -eq "true") { "install" } else { "browse" }
$copy = "C:/Yezi09A/product-$channel.apk"
Copy-Item $apk $copy
Copy-Item src-tauri/gen/schemas "C:/Yezi09A/product-$channel-acl" -Recurse
if ($channel -eq "browse") { python -B tests/check_apk.py $copy arm64-v8a x86_64 --browse }
else { python -B tests/check_apk.py $copy arm64-v8a x86_64 }
apksigner.bat verify --verbose --print-certs $copy
~~~

| 独立检查 | 安装版 | 浏览版 |
| --- | --- | --- |
| 大小和检查器 | 188592062 字节，通过 | 188590818 字节，--browse 通过 |
| 同次 ACL、Rust 注册、前端 CMD 与预期白名单 | Android 本地 main 30 个，一致 | Android 本地 main 30 个，一致 |
| REQUEST_INSTALL_PACKAGES、REQUEST_DELETE_PACKAGES | 均有，合计 5 项权限 | 均无，合计 3 项权限 |
| 具名查询 / 私有 InstallReceiver | 43 / 1 | 0 / 0 |
| 干净包检查 | 无回放标记，两个 ABI 均通过 | 无回放标记，两个 ABI 均通过 |

## 原样测试包 · API 36

全新独立 AVD Yezi09A，emulator-5596，Android 16 x86_64，1080×2400，420 dpi，WebView 133.0.6943.137。独立 ANDROID_AVD_HOME，-no-window -no-snapshot -no-metrics -no-audio -gpu swiftshader -dns-server 127.0.0.1。无账号。核对 AVD 名称与包名，飞行模式、Wi-Fi 关闭、无默认网络。仅用 `adb -s emulator-5596` 与本次调试 WebView。使用 adb install 安装基线，随后 install -r 原地覆盖，分别比对 base.apk、私有库与页面。强行附加 platform、channel、install 请求键未改变快照。

1. **基线与升级**。09 用应用已有命令保存 dark、en-US、16、125%、mirror.example、network 锚点。通过系统文档选择器保存一条从种子派生的 fixture/yezi09，名称 Review09A，移除标识符，仅 Android。离线同步 434 项，重载后保留。[09 网络组](device/09-anchor.png)、[安装版](device/install-settings.png)、[浏览版](device/browse-settings.png)。两版分别展开镜像、收起、退出设置、再进入，网络组顶部均为 457.10 CSS px，镜像值不变。编辑器关闭时可见当前值。
2. **设备、返回和监听**。两版均读到 16、x86_64。各自从设备页打开说明，系统返回依次关闭说明、回到设备页、再回首页。旋转横竖屏、Home 后重新进入、WebView reload 再访问设置。安装版 PID 3902、浏览版 PID 4736 各自不变，快照代次均从 5 增至 10。首次比较用访问过设置的文档与全新文档，因后者尚未挂载设置而少两个监听，改为同页配对。按 catalog、downloads、network、orientation、popstate 顺序，安装版冷文档 3/2/0/3/1，访问设置后 4/2/1/3/1，浏览版依次 2/1/0/2/1 和 3/1/1/2/1。两组前后同值。宿主并发测试另断言核心指针一致。
3. **键盘与边距**。初次硬键盘配置虽显示 mInputShown，截图无软键盘，未据此判定。仅本轮 AVD 设置 show_ime_with_hard_keyboard=1，点发现搜索，输入 Review09A。两版竖屏视口 412×818，横屏 818×388，软键盘时 412×523，系统 IME 上缘 1499 物理像素，126 + 523×2.625 约为 1499。导航底缘 523.05 CSS px，内容可滚至结果，水平溢出 0，按钮最小高度 55 CSS px。关闭键盘恢复 818，再返回退出搜索。[安装版](device/install-keyboard-result.png)、[浏览版](device/browse-keyboard-result.png)。
4. **代理**。只在隔离 AVD 设置测试回环、不可解析的 IPv4 数值和清空值，核对 network_settings 的 system、unavailable 和 direct。未请求代理上游。两版都显示回退直连，点重读后镜像仍为 https://mirror.example。界面不显示系统代理地址。[09](device/09-proxy-unavailable.png)、[安装版](device/install-proxy-unavailable.png)、[浏览版](device/browse-proxy-unavailable.png)。
5. **撤权与恢复**。仅在该 AVD 用同签名测试工具，`am instrument -w org.yezi.test09a/.GrantTest`，限定目标调试包且只有一条持久读授权时，调用 ContentResolver.releasePersistableUriPermission。只打印数量，09、安装版、浏览版均从 1 到 0。冷开同步报告文档不可用，取消重新选择后旧项目搜索仍命中 1 项。重选同一文档，若提供者换标识则重新确认保存，离线同步恢复 434 项。09 对照图采集前隐藏含短标识的按钮，不改布局。09A 只显示文档序号。[09](device/09-revoked-safe.png)、[安装版](device/install-revoked.png)、[浏览版](device/browse-revoked.png)。
6. **坏源与迟到结果**。另在原样浏览版加入第二份正文为 bad 的文件，确认后[部分同步](device/browse-mixed.png)，修订 4，失败 1，索引 2 为 manifest，目录 434 项。打开第一条的重选器，另一次真实保存仅删除第二份，修订 4→5。选择器返回已删除的文档时[提示来源改变](device/browse-late.png)，保留一条。仅文档同步失败 0，434 项。回收 PID 1973，核对 pidof 为空，冷开 2394，Review09A 命中 1。宿主另用替身覆盖根本没有选择器的远程清单编辑。

## 隔离样本回放 · API 36

使用第二台新建 AVD Yezi09AReplay，emulator-5580，Android 16 x86_64，飞行模式、无默认网络。两个回放包均从同一产品提交的另一份副本构建，单独 CARGO_TARGET_DIR，仅 x86_64。种子追加 yezi/fixture → org.yezi.fixture，回放副本 yezi-net 的 ClientBuilder 关闭代理、信任临时测试 CA，并把测试所需的两个 GitHub 主机与镜像占位域名限定至 127.0.0.1:18706。系统证书、hosts 和产品源码不变。只在请求时使用 `adb -s emulator-5580 reverse tcp:18706 tcp:18706`，下载完即移除。回放命令和时序见[journey.txt](journey.txt)。

- 首次回放脚本目录与单 ABI 参数错误，修正后因复制编译缓存缺少生成的 TauriActivity.kt，单独清理回放目标的 tauri 和 wry 后重建。5596 上的首次回放未命中样本目录，详情请求失败，未计成功。切至全新 5580，用独立叶证书替换直接当服务端证书的临时根证书，固定 HTTPS 正常。两项环境条件一并变更，未单独归因。回放包单独核对签名、原生库、Manifest 和回放标记，安装版 44 个具名包、1 个私有回执接收器，浏览版两项 0。回放标记会触发正式检查器拒绝，不计原样双包结果。
- 根目录运行 `python -B apps/mobile/tests/apk_samples.py C:/Yezi09A/samples --updates --mib 4`。仅使用自有同签名样本，签名 SHA-256 `b9ae9fd331cf8faa0f3999a789b497114c93458f673b1e11ef0c15e42a8c4dd4`，均显示 2.5.0。25.apk 为 `ebbda63474a587dafd19a8890db06d2b978c0f986d3df9af5a56180a562eafb4`，26.apk 为 `37f5d841a11b08f13b0869aadc15415e1039a8e7f4e2e1c31560b214e7d0a7c5`。两次 installed base.apk 均匹配。固定 GET 返回项目、releases/latest、YeziFixture-universal.apk 及真实摘要，README 404 为夹具预设。
- **浏览版**。用本次调试 WebView 调用真实 browse_detail refresh，取推荐键，start_apk_download 后轮询 apk_downloads，#25 核验通过。[我的](device/replay-browse-mine.png)无管理，[任务](device/replay-browse-verified.png)无安装。原样与回放浏览版均实测直接入口，安装返回 stale，关联预览、安装预览、管理、检查更新、查询授权、进入设置均返回 unavailable，安装行数不变。
- **拒绝与取消**。原地切换回放安装版，核对[目标与版本](device/replay-confirm.png)，确认后才[解释来源授权](device/replay-explain.png)。不授权返回[拒绝](device/replay-denied.png)，授权后返回[要求再次确认](device/replay-granted.png)，均无安装行。再确认创建系统会话，系统取消后第 1 行 active=0、installed=0。
- **回收和同签名切换**。重试到系统安装页，以 run-as 仅回收该调试进程 2677，pidof 为空，系统页仍在。点安装，接收器进程 3105 保存成功回执，SQLite `select seq,active,installed from apk_installs order by seq` 为 1|0|0 和 2|1|0。切到[原样浏览版](device/replay-receipt-browse.png)，连续读两次 enabled=false，受限命令均拒绝。两份回执合并摘要不变，仍 2|1|0。切到[原样安装版](device/replay-receipt-unknown.png)，未声明测试包可见性，重新查询仍 unknown，未记成功。换回[可见样本的回放安装版](device/replay-receipt-done.png)后仅第 2 行变为 2|0|1，连续读取 3 次无重复会话。
- **升级、打开、卸载**。真实 check_apk_updates 返回[新版本待核对](device/replay-update-found.png)。回放 #26 下载核验，UI 确认从 #25 到 #26，系统 UPDATE 后第 3 行 3|0|1，实装摘要一致，成功打开。管理弹窗分别显示[解除关联](device/replay-unlink.png)与[卸载确认](device/replay-uninstall-confirm.png)，解除关联只查看说明。系统取消卸载仍为 confirmed #26，重试确认后 pm path 为空，状态 removed，历史成功记录保留。

## 本机复验入口

在新隔离测试目录执行构建，避免覆盖留存包。原始副本与测试脚本留在 C:/Yezi09A，env.ps1 设置工具链，host.ps1 隔离宿主目录，package.ps1 从提交号提取源码，输出目录标签为 product 或 replay。life.py 和 doc.py 参数为 install 或 browse，ime.py 复核软键盘。它们使用 d.py 限定 Yezi09A 的序列号、AVD 名与飞行模式，专用文档在测试设备 Downloads 中。仅在全新同配置 AVD 重做上述种子与偏好后运行，选择器坐标随文件排序调整。grant/GrantTest.java 和 AndroidManifest.xml 是此次仪器测试源码，测试包与目标包用本轮隔离调试证书签名。

回放使用 replay.py 在副本内装配，local.py 提供固定响应，journey.py 和 replayd.py 只面向第二台 AVD。服务端 code.txt 分别为 25 和 26。复跑需新建临时测试 CA 与叶证书、重新打包，在两份原样包及回放包间保持同一测试签名。原样 APK 校验用留存各自的 schemas，不混用回放工程。首次安装与覆盖、界面选择和状态观测按本页顺序进行。原始日志不随仓库提交。

## 限制与收尾

两台 AVD 已关闭，adb devices -l 为空。回环转发及 WebView 转发均已移除，临时 HTTPS 服务停止，测试根和叶私钥删除。没有推送、分发或账号操作。无获准 ARM64 真机，真机系统栏、ROM、低内存和真实网络未验证。API 24–25 本轮未执行设备复测，本机仅有 API 36 系统镜像，沿用 08 旧 WebView 52 限制。设备信息读取失败由宿主替身注入。未跑 TalkBack、Apple 编译和链接、iOS 模拟器和真机、Linux/macOS、全工作区、远端 CI、真实第三方仓下载或正式签名。延续 [08 发布限制](../../android-08-release/evidence/decision.md)，本轮调试包不可作为发布候选。
