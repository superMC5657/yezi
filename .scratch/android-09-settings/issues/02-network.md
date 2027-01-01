# Android 09-02 · 镜像、代理、测速与配额

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-01](./01-appearance.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核系统代理探测与手动镜像配置。

## 交付

支持直连、切换和保存自定义下载镜像前缀、测速。该输入只设置 `active_mirror`，不修改系统代理。保存和测速复用 [镜像校验](../../../crates/yezi-net/src/mirror.rs)，自定义镜像只接受 HTTPS 域名，拒绝明文 HTTP、裸 IP 和内嵌凭据。

[系统代理探测](../../../crates/yezi-net/src/proxy/mod.rs) 在 Android 目标默认直连。由 Kotlin 提供能读取的代理配置和网络变化，核心按 ADR-0025 选择路由、刷新连接池。区分无代理与无法解析的配置，后者给出明确提示。显示各托管源配额及 GitHub REST Core、Search、GraphQL 的额度、重置和未知状态。

桌面行为参照 `switch_mirror`、`list_host_quotas`、`test_proxy`。

## 验收

- [x] 切换网络验证系统代理生效、更新和取消。选择直连表示不使用下载镜像，仍遵循系统代理。镜像自身请求按核心规则处理。
- [x] 固定请求验证登录与 API 不经下载镜像，校验清单与非 GitHub 文件不改写，测速失败保留上次有效配置。
- [x] 网络切换或换账号后旧测速和旧配额事件不覆盖新会话。不得在提示或日志泄露代理凭据。

## Comments

### 2027-01-01 · 开发验收

通过隔离验收。基线 6f2ce716，核心 538bc337，最终应用 bd7b1f68。Windows x64、Rust 1.101.0、JDK 24、Kotlin 2.3.10、Tauri CLI 2.11.4、adb 37。见[构建、设备与未跑项](../evidence/README.md)。

- Tauri commands 和 GPUI network_account 共用 network 门面。移动只传镜像选择，Kotlin 传默认网络与系统代理状态。API 36 飞行模式通过两条 adb reverse 接本机固定 502，无上游转发。保存 direct 后测速仍经代理，切端口后第二个代理收到 [CONNECT](../evidence/proxy.txt)，撤销后[显示未配置](../evidence/device/36-no-proxy.png)。失败不改镜像。UID 日志可见测试镜像域名，未命中凭据模式。
- [Rust 工作区节选](../evidence/rust.txt)。`cargo test --locked --offline -p yezi-net --lib -- proxy:: mirror:: signals::request_auth --skip test_proxy_ping` 36/36。`cargo test --locked --offline -p yezi-catalog --lib -- android_system_proxy checksum_manifest_fetched_from_original_url` 2/2。含换网退役连接池、GET 重试、镜像豁免、非 GitHub、登录/API 和原始校验清单。移动会话覆盖拒绝 HTTP、IP、凭据和重开。Gradle 原生单测 17/17。
- `pnpm --dir apps/mobile check` 157/157，其中网络 8。固定响应覆盖旧测速、换号/导入后旧回执和[各资源配额](../evidence/browser/mobile-quotas-dark.png)。实际网络漫游和账号切换未跑，使用核心事件和固定身份验证。主动过滤公网测速，ARM64 真机受阻。

### 2027-01-01 · 两轮评审复验

基线 6f2ce716，开发交付 abf2e30b，修复 77a45c71、f5d4f6e1。Windows x64、Rust 1.101.0、pnpm 10.33.0、Tauri CLI 2.11.4、JDK 24.0.2、NDK 29、adb 37。详见[固定提交、两轴发现、命令和未跑项](../evidence/review/README.md)。

- 隔离验收通过。最终包 API 36 飞行模式，`adb reverse` 接本机两个固定 502，不转发。直连测速的[两个代理端口](../evidence/review/proxy.txt)均收到 CONNECT，[撤销生效](../evidence/review/device/36-final-proxyoff.png)。保存镜像后离线测速失败，回收重开[仍保留镜像](../evidence/review/device/36-final-anchor.png)。1092 行测试 UID 日志未命中凭据模式。Android 无法确认上次网络身份，冷启动配额先显示未知。
- `cargo test --locked --offline --workspace -- --skip test_proxy_ping` 2940 通过、0 失败，59 忽略，1 公网项过滤。[定向测试](../evidence/review/rust.txt)含存活旧代理、503 重试、登录与 API、校验清单、非 GitHub、跨网络与账号旧配额、原生监听注册失败重试。`pnpm --dir apps/mobile check` 170/170，含网络 8，[配额](../evidence/review/browser/mobile-quotas-dark.png)使用固定响应。ARM64 真机受阻，实际漫游及换号未跑。
