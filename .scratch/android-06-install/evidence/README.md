# Android 06 · 系统安装验收

2027-01-01，`dev-android`。固定基线 `7ac3a03e6217cb4f107684a07ef9a386f1e21aa1`，被测实现 `21c12e4b55a173804b1915d02381b367c8308b7c`。开发验收覆盖三张工单。隔离模拟器可安装，ARM64 真机项受阻。未执行独立审查或发布。

## 调用与回归

Tauri 的 [install_app](../../../apps/tauri/src-tauri/src/commands.rs) 和 GPUI 的 [安装队列](../../../apps/gpui/src/stores/app_store/install/queue.rs) 共用 [install_app_attempt](../../../crates/yezi-core/src/services/facades.rs) 与桌面安装流程。Android 继承显式风险确认、发布凭据复核与互斥语义。移动壳只经 [核心安装门面](../../../crates/yezi-core/src/services/apk_download/install.rs)，复用 05 的选择、尝试与文件复核。系统写入、来源授权和包查询由内置 Kotlin 执行。没有新增桌面命令或插件功能。

Windows 10.0.19045 x64，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Tauri CLI 2.11.4、Rust/JS 2.13.0，Python 3.13.0，OpenJDK 24.0.2，Gradle 8.14.3，AGP 8.13.2，Kotlin 2.3.10，SDK 36，Build Tools 36.0.0，NDK 29.0.14206865，adb 37.0.0。[宿主测试节选](host.txt) · [构建、权限、签名与散列](build.txt) · [浏览器命令与目视对照](browser/README.md)。

| 命令 | 实测 |
| --- | --- |
| `cargo test --locked --offline --workspace --no-fail-fast` | 隔离 APPDATA、LOCALAPPDATA 和临时目录，2,897 通过，0 失败，59 默认忽略。含核心 404、架构守卫 29、移动壳 19、Tauri 库 35、GPUI 主程序 712。安装专项含核心 7、DB 1、桥接 4 |
| `python -B apps/mobile/tests/https_download.py`、`python -B scripts/test-offline-https-manual-archive.py` | 补跑两项忽略测试，各 1 通过。移动回环 7 次，覆盖错包、摘要不符、同长度替换、取消重试和换发布。其余 57 项未执行，涉及桌面专用夹具、性能、插件及其他平台 |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`、`cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 均通过。桌面默认能力，未做桌面真实安装 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build` | 无 yezi-desktop、yezi-scanner、yezi-plugins、gpui、rfd 或 openssl-sys |
| `pnpm --dir apps/mobile check` | 类型检查和 94 项通过，含安装 18 项。另跑 Chromium 141 固定 IPC 视口与桌面 Demo |
| 在 apps/mobile/src-tauri/gen/android 执行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` | 7 项通过。对写入的同一字节流验证替换、截断、增长和写失败，另验错误标识、无关回调、重复终态与失败分类 |

## 构建与隔离

按[移动壳指南](../../../docs/guides/android-shell.md)在 apps/mobile 串行执行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 `--target aarch64`。浏览版额外设置 `ORG_GRADLE_PROJECT_yeziInstall=false`，其余为 true。每包执行 `python tests/check_apk.py <apk> <ABI>`（浏览追加 `--browse`）、`apksigner verify --verbose <apk>`、`zipalign -c -P 16 4 <apk>`，均通过。以 `aapt2 dump permissions` 对照 [02 同散列浏览包](../../android-02-shell/evidence/emulator/README.md)。06 浏览版同样只有网络、网络状态和应用私有签名级动态接收权限。安装版额外声明 REQUEST_INSTALL_PACKAGES、未导出的 InstallReceiver 与种子中 43 个合法去重包名。无全量包查询、共享文件或外存权限。

- 初始 `adb devices -l` 为空。复制 03 专用 Yezi03 AVD，在独立 AVD_HOME 以 Emulator 36.4.9.0 和 WHPX 冷开，参数 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。仅操作 emulator-5578。Android 16 API 36 x86_64、WebView 133.0.6943.137、1080 × 2400、420 dpi。飞行模式，Wi-Fi 关闭，无外网路由。确认旧测试包为 03 散列 4e9f3cee…f699、仅一条测试详情、零收藏，在覆盖层移除此包。只安装叶子测试和自制样本。
- 在仓库根执行两次 `python apps/mobile/tests/apk_samples.py <不同新目录> --mib 4`。两份 plain.apk 都是无代码、无权限的 org.yezi.fixture，2.5.0 #25，4,202,898 字节，各自使用临时密钥。候选 SHA-256 为 `7fa1b7f85298a3e3574e2b3efe69307cae55fe23fedc2df750f6d923907cef65`，冲突对照为 `8d8a8dd310dbdc263ba7e30534582944c7e10050e79b6106531bd407dcc40fa0`。
- 回放使用仓库外副本。仅向副本种子追加 yezi/fixture，名称 Yezi Fixture、Android 标识 org.yezi.fixture，并在副本 yezi-net 的 client_registry.rs 为 api.github.com、github.com、mirror.fixture.invalid 配置进程内回环解析与临时 CA。保留证书检查，不修改 hosts 或系统信任。模拟器 `adb -s emulator-5578 reverse tcp:18706 tcp:18706` 接 127.0.0.1 上的 Python TLS 服务。[请求日志](emulator/https.txt)的 README 404 为预设响应。调试 WebView 通过真实 `browse_detail` 的 refresh 预热固定响应，界面离线读取缓存。触控用 adb input，截图用 exec-out screencap，状态用真实 IPC 和 run-as 只读查询。
- 固定 GitHub latest 响应中，样本 Release ID 733、tag v2.5.0、资产 ID 123、YeziFixture-universal.apk，下载路径为 `/yezi/fixture/releases/download/v2.5.0/YeziFixture-universal.apk`。缺摘要组省略 digest，核验组提供候选的 sha256。LocalSend 用[真实发布语料](../../../tests/fixtures/release-corpus.json)的仓库、标签、日期、文件名和大小，回放时补固定 ID 和下载路径。只验证[搜索](emulator/local-search.png)、[来源和选包](emulator/local-detail.png)，[返回值](emulator/final-local.txt)为 localsend/localsend v1.19.1，推荐 x64 APK。未实时访问上游、下载或安装 LocalSend。

## 设备结果

各组使用独立测试数据。日志中 SQLite 行按 seq、下载尝试、安装尝试、active、installed 排列。包路径已简写，省略空行和控件坐标，回执 XML 实体转为可读字符。

1. **确认与取消**　[无摘要](emulator/final-risk.png)需另勾风险，进入[用途说明](emulator/final-explain.png)再到[系统设置](emulator/final-settings.png)。[拒绝](emulator/final-reject.png)、[授权返回](emulator/final-returned.png)、[旋转](emulator/final-landscape.png)均为零会话，授权后直接传 allowUnverified=false 得 unverified。重新勾选并连续触控两次，仅一个[系统会话](emulator/final-system.png) 403326853，pending 时已安装列表为空。点系统取消后[可重试](emulator/final-cancel.png)。[尝试与回执](emulator/consent.txt)。
2. **替换与冲突**　重试确认框内仅将该测试文件首字节改为零，长度不变。[阻断并清理](emulator/changed.png)，安装表无新增。切换固定摘要，刷新后经下载 IPC 重新取得样本。预装另一临时密钥签名的同名自有包，确认后 581028588 返回[签名冲突](emulator/conflict-confirmed.png)，[没有成功记录](emulator/conflict.txt)，原包散列未变。测试者核对散列后手动移除自有冲突样本。系统设置收回授权，进程重建后[再试须授权](emulator/revoked-ask.png)，[授权返回](emulator/regranted.png)仍无新会话。手动确认才提交 456741754。[系统记录](emulator/revocation.txt)。
3. **完整路径**　深色主题，清空本次测试包环境后，从[发现搜索](emulator/journey-search.png)到[详情](emulator/journey-detail.png)、[下载核验](emulator/journey-download.png)、[目标确认](emulator/journey-confirm.png)、[授权返回](emulator/journey-return.png)、[系统安装](emulator/journey-system.png)和[成功核对](emulator/journey-success.png)。未在中间换包。PID 5176 回前台自行核对，冷开 PID 5671 [只有一条记录](emulator/journey-restart.png)，安装后 base.apk 散列等于候选。[完整回执](emulator/journey.txt)。
4. **进程回收与查询限制**　系统确认页用 `run-as com.yezi.mobile.debug kill -9 <该测试包 PID>` 结束 PID 5880，确认 pidof 为空，[系统页仍在](emulator/clean-reclaimed.png)。触控系统安装，接收器在 PID 6181 保存 success，核心尚未核对，仍为 1|0。用 `adb install -r` 依次切换同签名调试壳，保留同一份数据。[浏览版](emulator/clean-browse-tasks.png) enabled=false，不读写安装结果。[原样安装版](emulator/clean-x86_64-tasks.png)未声明测试包，系统成功仍显示待确认，[手动查询](emulator/clean-restricted.txt)无已安装项。换回可见该包的回放版，原会话 1301378410 [核对成功](emulator/clean-complete.png)，[我的应用](emulator/clean-replay-mine.png)只有一条。重复查询后同一行 0|1，未重装。[进程、原生回调与 SQLite](emulator/recovery.txt)。
5. **目视**　对照 [Tauri 浅色](browser/tauri-light.png)与[深色](browser/tauri-dark.png)，移动确认沿用灰阶、遮罩、面板、键值信息和主次按钮。横屏固定页脚，正文滚动，未勾风险时禁用确认。系统授权与安装页为 Android 自有界面。[WebView 测量](emulator/viewport.txt)主区无水平溢出，测得按钮高度至少 44 CSS px。

## 异常和边界

模拟器工具目录缺 aapt2，改用完整 SDK 后生成样本。初版回放种子漏填 icon、icon_bg、aliases，补齐后重新构建。调试端口有一次被 Node 拒绝，复查屏幕后重新连接。初次对照构建共用了回放的 Cargo 缓存，二进制检查发现两个 x86_64 对照包仍有测试端点，已废弃。用未改内容的原始依赖强制重编，再验动态库及上面第 4 组全流程。原样三包都没有测试地址、临时证书与样本标识。复验建议两份源码使用不同 CARGO_TARGET_DIR。构建有 JDK 原生访问和 Gradle 弃用提示。结束后撤销端口映射，关闭本地服务与模拟器，删除临时服务私钥，adb 无设备。

无获准使用的 ARM64 真机。ARM64 仅构建、签名、对齐及静态检查。未运行 API 24–25、TalkBack 语音、物理满盘、企业策略或开发者验证拒绝实机场景。写入异常、复核后替换、包名冲突、无关或迟到回调和系统失败分类由固定输入自动化覆盖。未执行正式签名、发布、推送、真实外部提交或后续阶段。
