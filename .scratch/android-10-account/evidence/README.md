# Android 10 · GitHub 账号开发验证

2027-01-01，Windows x64，`dev-android`，开发前基线 `1cf77df7bbbb0681f89beefdcce4b91e0fe6ff86`。产品代码和四个调试包来自 `71981d428731571088cce4ba35f23a8e38b11caf`，之后仅补测试和证据。限 10-01 至 10-03，未做正式评审。Status 沿用仓库的分诊标记，验收看各票 Comments。

[设备码](../issues/01-device.md) · [会话](../issues/02-session.md) · [消费者](../issues/03-actions.md) · [测试节选](tests.txt) · [APK 检查](apk.txt) · [API 36](device.md) · [API 24](api24.md) · [双语与窄屏回放](visual.md)

两渠道的原样调试包均通过 API 24 和 36 模拟器离线验证。API 36 的两组模拟账号各在两个回放包中完成登录、失效、重登及换号。全部 170 张 PNG 仅保留在本地，含 API 36 的 66 张、API 24 的 18 张、浏览器替身 52 张账号截图和 34 张页面回归图。所有图片均可解码且有索引，API 36 另附逐张 SHA-256。

## 交付与对应关系

| 提交 | 内容 |
| --- | --- |
| `c8d10101` | 共享 OAuth 授权尝试、会话投影、头像、配额及注销，扩展备份排除测试 |
| `4fe360ad` | 移动壳命令、事件、系统浏览器与剪贴板、备份和传输排除、APK 检查 |
| `50944f56` | 我的、设置与项目入口，目的提示、返回、刷新和消费者身份检查 |
| `71981d42` | Android 异步桥回执类型、窄屏长名称与状态变化定位 |
| `7d99bb8e` | 核心竞态、移动三场景、账号读写故障及未上线消费者替身，界面回放脚本 |
| `3c7d989a` | 主机访问凭据与登录身份隔离、草稿与管理记录保留、同代授权刷新乱序 |

- 桌面 Tauri 的 [账号卡](../../../apps/tauri/src/components/OAuthAccountCard.tsx) 通过 [commands.rs](../../../apps/tauri/src-tauri/src/commands.rs) 进入 `rt.oauth()`，GPUI [账号卡](../../../apps/gpui/src/views/settings/oauth_account_card.rs) 经 `core.oauth()`。四个命令是 `oauth_device_start`、`oauth_device_poll`、`get_oauth_user`、`oauth_logout`。两端沿用 [OAuthFacade](../../../crates/yezi-core/src/services/facades.rs)、[共享登录提交和撤销](../../../crates/yezi-core/src/services/oauth.rs)、[设备协议、账号快照与缓存清理](../../../crates/yezi-catalog/src/oauth/mod.rs) 和 [运行时 401 处理](../../../crates/yezi-core/src/runtime.rs)。本步未改两桌面目录、根依赖与锁、共享种子或产品默认配置。
- 移动 [会话](../../../apps/mobile/src-tauri/src/session/account.rs) 限定为 `mobile_account` 与 `account_action`。前者调用同一门面的[移动投影](../../../crates/yezi-core/src/services/oauth/account.rs)，复用设备码请求、轮询分类、身份查询、凭据提交和注销。后者只接收复制或打开、当前尝试号。移动端先展示用户码，由用户分别复制和打开浏览器，避免自动切到外部应用后看不到码。仅打开固定授权页，不向浏览器传用户码。无法打开时可手工访问。剪贴板标为敏感，系统仍可能保留用户主动复制的内容。
- [GitHub 设备流程](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow) 的最小间隔和降速由核心执行。设备请求 POST 禁止重定向，按系统代理出站。空 Client ID 使用 `config/yezi.toml` 的公开默认值，公开覆盖值随尝试固定。移动端要求身份读取成功后才提交授权。WebView 只拿显示用的用户码、固定地址、状态、权限、公开 Client ID、账号名和内存头像。服务端设备码仅在核心内存，挂起标记不含号码。进程重建提示重新登录。WebView 重载可以重新读取仍有效的尝试。唤醒、降速、10 次连续故障停止、截止时间、取消及迟到结果分别验证。
- [ADR-0020](../../../docs/adr/0020-token-plaintext-risk-acceptance.md) 继续适用。OAuth 令牌在私有 SQLite 明文持久化，未接入 Keystore 或系统凭据桥。仍存在能读取沙盒或调试进程者取得明文的风险。通用设置、WebView 存储、备份白名单及诊断输出均不增加凭据通道。Android 禁用备份，API 31+ 另通过 [数据提取规则](../../../apps/mobile/src-tauri/gen/android/app/src/main/res/xml/data_extraction_rules.xml) 明确排除云备份与设备迁移。核对打包结果、核心导出白名单和日志样本，未做厂商设备迁移实测，未提前实现 20 的移动导出或诊断包。
- OAuth 用户与托管源令牌分别判定。临时失败保留用户并标记离线。401 使用原有按请求代次吊销和通知路径，手动退出走同一清理入口，保留本地收藏、草稿和应用管理记录。换号后重读资料、授权与配额。头像只取 GitHub 头像域名下有界的位图，失败显示首字母。账号事件和积压恢复触发快照重读。
- [登录目的与身份守卫](../../../apps/mobile/src/AccountAction.tsx) 使用会话代次、目标与所需权限。公开内容留在原页面，授权和取消均不会重放操作。确认时再次读取当前账号。未来接入实际写命令时还需在核心复核发起代次及目标。广场、Star、关注和画像目前只用[消费者替身](../../../apps/mobile/tests/account.test.tsx)，没有发布真实写入口。

## 运行与复验

环境为 Rust 1.101.0 MSVC、Node 24.14.0、pnpm 10.33.0、Python 3.13.0、OpenJDK 24.0.2、Gradle 8.14.3、NDK 29.0.14206865、Build Tools 36.0.0。隔离根 `C:/Y10`，`env.ps1` 分开临时目录、APPDATA、LOCALAPPDATA、Android 用户目录和 Cargo 输出。依赖缓存从 [09A 复验](../../android-09a-platform/evidence/review/README.md) 复制，Cargo 离线。构建和设备使用不同目录。仅用空白 AOSP 模拟器和两组虚构身份。

| 运行 | 结果 |
| --- | --- |
| `pnpm --dir apps/mobile check` | 类型检查及 12 文件 225 项通过，其中账号 22 项。详情、收藏与未来消费者替身覆盖匿名、权限不足、恢复后重新确认、旧回调、目标变化、页面销毁和旧配额消失 |
| `cargo test --locked -p yezi-mobile --lib` | 42 通过。相同离线目录 droid、fruit、both 分别验证 Android 安装、Android 浏览、模拟 iOS 浏览。共同读取匿名会话、拒绝无有效尝试的系统操作、退出、重开和收藏保留。无桥、拒绝、超时、迟到、OAuthExpired 和 Resync 独立注入 |
| `cargo test --locked -p yezi-catalog --lib oauth::` | 34 通过，含代理、分类、权限、主机回退与私有缓存撤销 |
| `cargo test --locked -p yezi-core --lib` | 最终 444 通过、5 忽略。含 9 项新增[账号测试](../../../crates/yezi-core/src/services/oauth/account/tests.rs)，无原生存储桥，SQLite query_only、损坏用户和缺表、旧读取、同码迟到、同凭据重新登录、重复 401、旧权限、托管源回退、私有数据注销和备份白名单 |
| `cargo test --locked -p yezi-core --test architecture_guards` | 29 通过。Windows 运行 `cargo run --locked -p yezi-core --example android_core_smoke -- C:/Y10/smoke` 离线命中 LocalSend |
| `python -B scripts/check-android-core.py` | AArch64 普通与隔离配置、测试目标检查、库及示例链接通过。示例仅需 libc、libdl、libm。仅交叉编译和链接 |
| `cargo test --locked -p yezi-tauri -p yezi-gpui -- --skip test_proxy_ping` | 实际过滤 0。Tauri 45 通过、4 忽略，GPUI 716 通过、11 忽略。覆盖桌面账号卡、取消、延迟、权限、配额与备份。未重新在旧基线运行 |
| `pnpm --dir apps/tauri exec vitest run OAuthAccountCard oauth SettingsView settingsStore src/styles/layout.test.ts countDisplay ipcArgsNaming noDirectInvoke` | 10 文件 207 通过 |
| 单独运行忽略项 | 生产代码相同的测试程序中，`python -B apps/mobile/tests/https_download.py` 通过受控 HTTPS 传输 1 项。按 09A 方法运行固定 Bun 1.5.0 的核心 managed 3 项和两桌面 fixed_plugin_packages 各 1 项，含工作进程运行时的 401。单列，不叠加到默认套件。真实 NSIS 与其余忽略项未执行 |
| 前端与后端检查 | `cargo fmt --all -- --check`、`cargo clippy --locked --offline -p yezi-mobile --tests -- -D warnings`、`cargo clippy --locked --offline -p yezi-core -p yezi-catalog --lib --tests --no-deps -- -D warnings` 全部通过。APK 脚本 `python -B apps/mobile/tests/test_check_apk.py` 9 项通过 |
| Android 工程 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` | 21 通过，0 跳过。含前后台、拒绝打开、处理程序异常、剪贴板输入约束 |

桌面测试与 APK 使用上述生产代码。共用核心首次 442 项通过，追加测试后重跑 444 通过。宿主验证使用工作树中对应代码。APK 从提交导出，便于独立复验。

## 调试包

全部在 `C:/Y10/`，包名 `com.yezi.mobile.debug`，版本 0.4.3 #4003，最低 API 24，目标 36。测试签名 v2，证书 SHA-256 为 `c83901d8e72d901cae781978757f7057b1a97fedad25d012d433b30ab4038ceb`。无正式签名。

| APK | 字节 | SHA-256 | 验证范围 |
| --- | ---: | --- | --- |
| product-install.apk | 190180929 | `c22c048440fbca373e67ddb7cb1826df1a62e180cf9b0828a281fbea4e144c4b` | 原样安装，arm64-v8a 和 x86_64 |
| product-browse.apk | 190179685 | `a3775fb0b4f263252f1a9cfb15901125112f06cdc2ebcbd995f487b5df7b722a` | 原样浏览，arm64-v8a 和 x86_64 |
| replay-install.apk | 97005988 | `2e2e46757b638ecae59f6d4e82ed59d9e5b552f8c907f084f589a98fc6d69a39` | 回放安装，x86_64 |
| replay-browse.apk | 97004744 | `9c21b2b64bff483d760c16bce333240120a5297a617dd0ddc57aef023e7c21bb` | 回放浏览，x86_64 |

按[移动构建指南](../../../docs/guides/android-shell.md)每次只构建一版。以 `git archive 71981d42` 导出两个独立目录，接入本地依赖。原样和回放分别用 `C:/Y10/baseline` 与 `C:/Y10/replaytarget` 作 CARGO_TARGET_DIR。原样在 apps/mobile 运行以下步骤。回放只传 x86_64，在回放副本的网络客户端构建处绑定三个 GitHub 域名至隔离回环服务并信任测试根。回放服务与测试流程见[设备记录](device.md)。

~~~powershell
$env:ORG_GRADLE_PROJECT_yeziInstall='true'
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
$apk='src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk'
python -B tests/check_apk.py $apk arm64-v8a x86_64
apksigner.bat verify --verbose --print-certs $apk
# 先留存 APK 与同次 src-tauri/gen/schemas，再构建浏览版
$env:ORG_GRADLE_PROJECT_yeziInstall='false'
Push-Location src-tauri/gen/android
./gradlew.bat --offline :app:clean
Pop-Location
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
python -B tests/check_apk.py $apk arm64-v8a x86_64 --browse
apksigner.bat verify --verbose --print-certs $apk
~~~

四个包逐一复验。每个包对应 `C:/Y10/<包名去扩展名>-acl` 和 `verify-<包名去扩展名>/apps/mobile` 中的同次授权及检查脚本。32 个本地主窗口命令由前端、Rust 和生成授权三方核对。两安装版均为 5 项权限、43 个具名查询和 1 个私有安装回执接收器。两浏览版均为 3 项权限，无安装卸载权限、具名查询或接收器。四包均通过数据传输排除检查。从 APK 解压原生库，检索临时根 PEM 和 DER，两个原样包的四份库均未检出，两个回放包均检出。两种构建不共用验收结论。

## 失败尝试与边界

- 初次 Tauri 目标构建在异步命令宏报 E0277、E0597。宿主条件编译没有展开这段宏。桥返回 `Reply<bool>` 后重新导出，共四包完成。初次前端回归 202/203，补齐 iOS 通用账号只读请求断言后通过。HTTPS 固定测试首次缺 openssl，按 09A 环境加入 Git 的 usr/bin 后复跑通过。
- 浏览版回放首次换号脚本在原账号仍有效时过早断言新用户名。改为等待身份、会话代次与授权阶段，再检查旧 401 返回后的状态。设备相关复跑与局限分别见 [API 36](device.md) 和 [API 24](api24.md)。
- 受阻项为无可用 ARM64 真机和 Apple 工具链。iOS 核心编译链接、移动壳构建、模拟器、真机均未验证。iOS 替身仅验证通用契约。未执行真实 GitHub 授权、真实写操作、厂商 ROM、TalkBack、低内存回收、全工作区或远端 CI。沿用 [08 发布限制](../../android-08-release/evidence/decision.md)，无发布、推送或标签。
