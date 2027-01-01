# Android 10 复验与 09A、10 集成

2027-01-01，Windows x64，本地 `dev-android`。固定基线 `1cf77df7bbbb0681f89beefdcce4b91e0fe6ff86`，最终产品 `23c6bc98a5183b3420099bb78311909f7886095c`。范围为 [10 规格](../../spec.md) 和 [01](../../issues/01-device.md)、[02](../../issues/02-session.md)、[03](../../issues/03-actions.md)。[09A](../../../android-09a-platform/evidence/review/README.md) 仅做集成测试。[08 正式发布受阻](../../../android-08-release/evidence/decision.md) 的条件保持不变。无推送、标签或发布。

[开发验收](../README.md)保留七个开发提交的证据。此处从 `3cb05c5e` 开始，两轮均验证固定 ref 和非空 `git diff --merge-base 1cf77df7bbbb0681f89beefdcce4b91e0fe6ff86`，分别列出 7、8 个提交，`git ls-files --others --exclude-standard` 均为空。排除已有的 .gitignore 修改。每轮由两名独立、全新上下文的只读代理并行检查规范和规格。第二次修复后仅测试和记录。

## Standards

**第一轮**　7 项，`83b04f9f` 处理。

1. 高，ADR-0045。镜像保存回执从过期引用重建配额。换号时同步清空 `NetworkSettings` 的状态和引用，验证镜像写入与新配额读取交错。
2. 中，ADR-0045。平台固定不支持的操作也显示按钮。启动能力分别声明复制与浏览器验证，缺失时仍有手工信息，命令执行前再校验。
3. 中，ADR-0008。连续十次失败后丢失用户码。核心停止轮询、清除设备凭据并拒绝系统动作，仅到原截止时间保留展示信息。到期定时器只触发本地读取。
4. 中，CONTEXT.md、ADR-0008 及 09 设置规格。独立账号组不记录分组位置。账号卡归入网络组，保留 `settings-account` 锚点并复用焦点记忆。
5. 低，ADR-0040。复制回执永久替换按钮文字。复用 `useCopy` 和 `CopyIcon`，受限系统调用成功后切换对勾与读屏名称，1.5 秒恢复。
6. 低，AGENTS.md。补齐[移动壳指南](../../../../docs/guides/android-shell.md)中的账号命令和受限验证操作。
7. 低，判断项 Primitive Obsession。用 `AccountStatus`、`AccountFlow` 约束核心状态，保留 snake_case 线协议。

**第二轮**　4 项，`23c6bc98` 处理。

1. 高，ADR-0045。取消先于开始抵达时，预测的尝试号尚不存在。现在用开始时的账号代次和尝试号请求中止，核心在同一把锁下使迟到的开始失效，或结束已经登记的这一轮。覆盖两种到达次序、旧尝试与换号。
2. 中，CONTEXT.md、ADR-0012、ADR-0025。头像与授权请求共用 API 连接池。头像使用独立的禁止重定向 CDN 池，保留来源、大小和格式限制。未观察到带令牌下载头像。
3. 低，ADR-0025。图片解码失败会留空。失败显示首字母，地址更新后重试。
4. 低，判断项 Primitive Obsession。`Option<u64>` 同时承载尝试号和提交约束。用 `PollContract` 明确设备码轮询和可恢复会话各自的身份与截止时间要求。

## Spec

**第一轮**　6 项，`83b04f9f` 处理。

1. 高，10-02「注销后清除私有快照和待处理写入」。删除发布记录或 Star 快照失败会留下半清理状态。撤销时把持久化变更放入同一事务，提交后再更新内存。触发器故障下验证回滚与重试。
2. 高，10-01「等待、拒绝、过期、取消和断网分别可恢复」。恢复弹窗时首次读回前按返回会丢失取消。保留关闭意图，读取有效尝试后先取消，不排轮询。
3. 中，10-03「个人标记不得闪现上一账号的值」。待保存镜像不能恢复旧配额，延迟读取期间也保持清空。
4. 中，10-02「权限不足时提供重新授权入口」。确认前同代权限读取同步刷新界面。失权时阻止提交，再点操作可重新授权。
5. 中，10-02「匿名、授权失效与读取失败有不同提示」。启动失败时账号入口显示失败，弹窗可直接重试启动。
6. 中，10-02「长用户名不遮挡授权状态和退出入口」。重开账号时撤下登录成功提示。覆盖成功后立即重开及退出按钮边缘命中。

**第二轮**　2 项，`23c6bc98` 处理。

1. 中，10-02「模拟本机存储失效」。换号写入失败时原来先撤销 A，存储错误会被代次变更吞掉。清理旧记录和写入 B 共用事务，拒写用户快照时保留 A 的代次、身份和私有缓存并显示存储失败，重试成功后再清除旧数据。
2. 中，10-02「失效只通知一次」。将持续显示的失效状态与新发生的状态变化区分。恢复过期快照不重复弹出警告，下一账号失效仍通知。

两轮均未发现超范围实现。两轴独立计数，交叉发现分别保留。

## 跨端契约

Tauri [账号卡](../../../../apps/tauri/src/components/OAuthAccountCard.tsx) 经 [commands.rs](../../../../apps/tauri/src-tauri/src/commands.rs) 转发，GPUI [账号卡](../../../../apps/gpui/src/views/settings/oauth_account_card.rs) 使用 `core.oauth()`。两端的 `oauth_device_start`、`oauth_device_poll`、`get_oauth_user`、`oauth_logout` 复用 [OAuthFacade](../../../../crates/yezi-core/src/services/facades.rs)。[移动入口](../../../../apps/mobile/src-tauri/src/session/account.rs) 的受限快照与操作走[核心会话](../../../../crates/yezi-core/src/services/oauth/account.rs)，沿用[身份提交](../../../../crates/yezi-core/src/services/oauth.rs)、[撤销与私有数据清理](../../../../crates/yezi-catalog/src/oauth/mod.rs)和[运行时 401 处理](../../../../crates/yezi-core/src/runtime.rs)。两桌面、配置、共享种子、根依赖和锁文件对固定基线无差异。

移动只向页面提供用户码与固定验证地址。凭据按 ADR-0020 存在沙盒 SQLite，能读取沙盒或调试进程者仍可能读取明文。用户主动复制后，系统剪贴板可能留有用户码。未接入 Keystore。未执行真实授权、真实写操作或厂商迁移。Star、关注、画像与广场评论用消费者替身验证，接入相应页面后仍须端到端验证。


## 环境及复验入口

2027-01-01 本机 Windows x64。Rust 1.101.0 MSVC、Node 24.14.0、pnpm 10.33.0、Python 3.13.0、Chromium 141.0.7390.37、OpenJDK 24.0.2、Gradle 8.14.3、NDK 29.0.14206865、Build Tools 36.0.0。构建、运行日志、脚本在 `C:/Y10R`，设备在 `C:/Y10RD`。分开 TEMP、APPDATA、LOCALAPPDATA、Android 用户目录和 AVD。Cargo 离线，分别复制开发期宿主、目标及依赖缓存，不使用开发期 APK 代替复验。使用临时调试证书和虚构身份。

[测试结果](tests.txt) · [构建与签名](apk.md) · [浏览器截图](visual.md) · [设备记录](device.md) · [本地截图 SHA-256](sha256.txt)

- 首轮移动宿主 42 项、核心 OAuth 14 项、目录层 OAuth 35 项、移动前端 233 项通过。原子撤销用例在修复前复现了删除发布记录失败后内存仍有账号、数据库凭据却消失的问题。第二轮核心 OAuth 16 项通过，先阻断令牌写入，最终工作区将拒写位置设在后续用户快照写入。
- 最终移动端 `pnpm --dir apps/mobile check` 类型检查及 12 文件 235 项通过，其中 32 项账号用例。生产前端构建成功。离线 IPC 回放来自 `23c6bc98` 的移动代码，Tauri 演示产物取自 `83b04f9f`，两提交间桌面前端无变化。账号 56 张，另六组 81 张，含桌面演示 12 张。均通过脚本验证，可解码。开发期 170 张 PNG 仍在，复核其中 66 个设备图摘要一致。
- 原样 APK 工程以 `-PyeziInstall=true`、`false` 分别运行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`，两次各 21 项通过，均无跳过。覆盖文档 3、安装及传输 11、网络 1、包访问 4、验证动作 2。生成代码有弃用提示，JDK 有原生访问警告。
- `python -B scripts/check-android-core.py` 通过普通和隔离配置、测试目标检查、库和示例链接。AArch64 ELF 动态依赖仅 libc、libdl 和 libm。交叉编译不代表 ARM64 上运行。格式检查、APK 检查器 9 项、CI 计划 7 项通过。
- 核查最终 Tauri 注册表 152 条，其中 commands 150、z_log 2，均在[对照表](../../../android-client/coverage.md)命令行中各出现一次。GPUI 账号卡发起、轮询、退出，AppStore library 读取身份。桌面前端 `pnpm check` 默认 198 文件 2591 通过、1 项跨仓夹具测试跳过。桌面 `build` 及 `build:demo` 成功，独立输出到 C:/Y10R/desktop-dist、demo。保留 React act 提示。
- 在 Windows 上以隔离 `APPDATA`、`LOCALAPPDATA`、`TEMP` 和 `CARGO_TARGET_DIR` 运行 `cargo test --locked --workspace --no-fail-fast`。构建 3 线程、测试 5 线程，退出 0。共 2972 通过、0 失败、59 默认忽略，未过滤。含移动 42、GPUI 716、Tauri 45、核心单测 448、架构 29、Tauri 升级桥 5、目录层单测 604、网络 201。另运行核心 `android_core_smoke` Windows 宿主示例，离线命中 LocalSend。
- 共享路径由 Android 安装、Android 浏览、宿主模拟 iOS 三组验证。同一离线目录的 droid、fruit、both 覆盖平台回退、空选、详情、收藏与重开。账号用例在三组中均核对目的、匿名返回和不自动写入，另覆盖缺少或未知的复制与浏览器能力。权限、回执、存储及旧会话故障分别在核心或壳边界注入。iOS 仅为宿主替身。
- 以 `tests/fixtures/split_release.json` 单元素数组生成独立的 `C:/Y10R/split/catalog.json`，将 `YEZI_052_FIXTURE_DIR` 指向该目录。工作区生成 Tauri、GPUI 交接数据和共享详情，GPUI 再运行 `split_confirm_displayed_release --ignored`。同目录重跑 `pnpm check`，198 文件 2592 全过。两壳的模拟复制内容逐字节等于各自提交内容，Cumora v0.21.1 和 RustDesk 1.5.5 的完整发布目标均与对方及核心一致。未访问真实仓库。
- **额外执行 33 项默认忽略测试，全部通过，单列计数。** 基于同次工作区测试程序，使用与配置 SHA-256 一致的 Bun 1.5.0 和两个离线回显包。核心 managed 3、两桌面 fixed_plugin_packages 各 1、插件库标注依赖固定 Bun 可执行文件的 22 项。GPUI 另有 runtime_scenarios 3 和上面的跨仓确认 1。移动核心 `python -B apps/mobile/tests/https_download.py` 1 项。桌面 `scripts/test-offline-https-manual-archive.py` 1 项，临时运行器仅将 cargo 启动行替换为工作区已编译的 yezi_desktop 测试程序，同一回环 TLS 服务、请求和断言。其余 26 项默认忽略测试未执行，包括本机应用扫描、专用桌面和剪贴板、真实 NSIS、额外发行包、隔离运行模式及跨操作系统夹具。
- 在导出的产品提交运行 `node --test scripts/release-ci.test.mjs scripts/bump-version.test.mjs scripts/build-latest-json.test.mjs` 16 项及 `python -B scripts/test-release-corpus.py` 4 项，均通过，限离线模拟。
- `cargo build --locked -p yezi-tauri -p yezi-gpui` 默认构建通过。Windows 文件版本均为 0.4.3，产品名分别为 YeZi、YeZi Preview。GPUI 的 preview 编译标记命中一次，stable 为零。`cargo fmt --all -- --check` 及 `cargo clippy --locked --workspace --all-targets -- -D warnings` 均通过。

## 设备结论与边界

[设备集成复验](device.md)以 125 张本地 PNG 和[脱敏观测](device-observations.txt)记录。两版原样 APK 在 API 24 与 36 均核对在机摘要、身份、授权能力、匿名浏览、输入法、断网与返回。API 24 使用 WebView 113，本轮未用原厂 52 运行。API 36 浏览版的受限命令被拒，安装表保持为空。两个渠道的系统触控和 Tab 均可从外观切至网络锚点。脚本只调用 focus() 时未切换，首次等待超时，不能将它计为通过。

API 36 两种回放包用模拟 A、B 账号验证系统交互、延迟、拒绝、熔断、注销、重登、存储失败和恢复。拒写 B 保留 A 及其配额 1001。换号成功后为 B 的 2002，旧 401 无影响，当前失效一次。320×582、150%、16 号字下，[英文深色](device/narrow-en-US-exit.png)和[中文浅色](device/narrow-zh-CN-exit.png)分别在成功后 1.37、1.49 秒命中退出键上、中、下三点并用系统触控退出。另用回放包测 API 24 全局授权和 API 36 自有样本受控安装、回执跨渠道隔离、#25→#26 覆盖、启动和卸载。进程回收时首次脚本对已断开的 WebView 取证失败，核实原有未决记录后继续。两种回放包都因携带自有夹具而被原样包检查器拒绝，符合预期。

- **通过**　本机可执行的两轮修复验证、宿主能力组合、Windows 双桌面回归、双 ABI 调试包校验、两版模拟器离线主流程、固定身份及自有 APK 的隔离回放。
- **受阻**　缺 ARM64 真机、Apple 工具链及设备，未验证 iOS 核心编译链接、移动壳构建、模拟器或真机。正式签名、地区、渠道和真机验收仍按 [08 决定](../../../android-08-release/evidence/decision.md)处理。
- **未执行**　真实 GitHub 登录和写入、真实第三方下载、厂商 ROM、API 25、TalkBack、真实低内存回收、设备迁移、桌面交互窗口、Linux、macOS 与远端 CI。09A 文档授权和混合坏源未在这批模拟器重做全套，保留[09A 设备记录](../../../android-09a-platform/evidence/review/device.md)及本批宿主、前端固定响应和原生单测结果。未实施 11。

Standards 共 11 项，最严重为取消先于开始到达仍可能恢复已取消登录及旧账号配额重现，均已修复。Spec 共 8 项，最严重为撤销清理中途失败导致凭据与私有状态不一致，已修复。
