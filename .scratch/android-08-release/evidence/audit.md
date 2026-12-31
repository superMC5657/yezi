# Android 08-02 · 移动自动化与包内隐私

产品基线 `dev-android` 的 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8`，候选源码 `b439997f55b596758563636fde95dc982b2da6a5`。宿主 Rust 使用基线，`git diff --stat 474ae06e..b439997f -- apps/mobile/src-tauri/src crates apps/mobile/src-tauri/Cargo.toml` 为空。前端采用固定响应。检查器和负例测试对应 `26d8c607c6c68830a4d73cbf560512bbfc4d390a`。测试 APK 启用本阶段的 Gradle 测试身份 `-PyeziTestVersionCode=N`。Windows x64，Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Python 3.13.0、OpenJDK 24.0.2、Android Build Tools 36.0.0、NDK 29.0.14206865。

## 宿主回归

- `pnpm --dir apps/mobile check` 包含 TypeScript 和六个测试文件。基线首次 127 通过、1 失败。`downloads.test.tsx:107` 在 1083 ms 内没有找到「设备可用空间不足」。原样运行 `pnpm --dir apps/mobile exec vitest run tests/downloads.test.tsx` 三次，均 26/26。未改源码和超时值，完整命令再跑三次均 128/128。
- 增加系统版本授权场景后首轮 131/132，另一下载用例点击后没有产生调用，读取 `start.mock.calls[0][0]` 失败。两处均在按钮出现时直接点击。测试改为等候按钮可用，再执行点击并保持结果断言。完整命令三次和本组独立复跑一次均 132/132，覆盖图标 7、启动 13、目录 30、下载 26、安装 43、更新 13。
- 独立 C 盘 `CARGO_TARGET_DIR`、`TEMP`、`TMP`、`APPDATA` 和 `LOCALAPPDATA`，`CARGO_BUILD_JOBS=3`。运行 `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib`，Core 426 通过、5 默认忽略，移动 21 通过。覆盖缓存丢失后保留私有数据库、授权、延迟查询、下载与安装失败、过期回执、更新和重建。忽略项中 1 个 NSIS 与 3 个受管 Bun 用例依赖桌面专用夹具，本组未执行。
- 第五个忽略项 `private_https_transfer_and_inspection` 由 `python -B apps/mobile/tests/https_download.py` 补跑，1/1 通过。OpenSSL 3.5.5，临时证书与固定响应。只读本机 `127.0.0.1` 随机端口上同一条测试路径，7 次 GET 均返回 200。桌面回归若也执行同一脚本，统计不相加。
- `python -B apps/mobile/tests/test_check_apk.py -v` 六组通过。固定输入覆盖非测试身份、调试标志、API 差异、额外权限、备份、明文通信、组件暴露、宽泛查询、重复条目、错误 ABI、缺少授权标识、额外原生库、桌面和签名文件、错摘要、同码、降级、错证书、多签名及缺少 v2。该组只测检查器的判断。
- 无签名预热包首次检查发现优化后的 x86_64 代码把 `device_info` 分为 `device_i` 与 `ice_info` 两段比较，按连续明文查找会误报缺失。Release 检查改以各 ABI 中完整的 `allow-*` 标识、生成的权限映射与 `generate_handler!` 注册表三方核对，预热包复验通过。保留 JNI、DEX 和调试版命令检查。此处不据静态结果认定 IPC 已在设备运行。

## 调用与数据边界

- [桌面 Tauri](../../../apps/tauri/src-tauri/src/commands.rs) 的 `get_startup_snapshot` 与 [GPUI](../../../apps/gpui/src/stores/app_store/startup.rs) 的 `load_startup_snapshot` 均读 `CoreRuntime::startup_snapshot`，目录经 [catalog 门面](../../../crates/yezi-core/src/services/facades.rs)。[移动会话](../../../apps/mobile/src-tauri/src/session.rs) 复用同一核心和目录门面，系统包查询、确认与结果经[内置桥](../../../apps/mobile/src-tauri/src/session/installs.rs)。
- 在仓库根分别以 `aarch64-linux-android`、`x86_64-linux-android` 运行 `cargo tree --locked --offline -p yezi-mobile --target $target -e normal,build --prefix none -f '{p} {f}'`。两棵树的工作区包均为 `yezi-mobile`、`yezi-core`、`yezi-catalog`、`yezi-recommend`、`yezi-db`、`yezi-net`、`yezi-assets`、`yezi-model`。无 `yezi-desktop`、`yezi-scanner`、`yezi-plugins`、`tauri-plugin-*`、`openssl-sys`、`native-tls`。reqwest 0.12.28 启用 `rustls-tls-webpki-roots`，libsqlite3-sys 0.30.1 启用 `bundled`。
- [PackageAccess.kt](../../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/yezi/mobile/PackageAccess.kt) 按目标包调用 `getPackageInfo`，未见全设备枚举。[手动检查](../../../crates/yezi-core/src/services/apk_download/updates.rs) 只将确认可见且允许查询的项目 ID 传给 `release_checks`。包名与行标识在本地用于拒绝迟到结果。按项目请求发布仓可能向相应服务暴露被查询的项目。
- [文件传输](../../../crates/yezi-net/src/transfer.rs) 使用 GET，连接错误经 `http_err_reason` 处理。[下载事件](../../../crates/yezi-core/src/services/apk_download.rs) 记录跟踪标识、结果或错误类型，[安装事件](../../../crates/yezi-core/src/services/apk_download/install.rs) 记录跟踪标识与状态。失败、中断与取消在任务结束时清理，重试登记后由[注册表](../../../crates/yezi-core/src/services/apk_download/registry.rs) 清理旧尝试。以上是源码和宿主边界证据，设备日志、联网和实际占用需独立核验。

## 早期包排查

`1f75cdb8932981644fc5fee1cf1b15e1e4e15733` 构建的 #4003 测试包，SHA-256 `8229017630a3b803d32bae707ca7379badd0ec36bd8e2e354868b5795225a9b6`。早期构建在下一份 APK 编译时退出，本包已弃用，不参与最终升级演练。用 Build Tools 36.0.0 直接对 APK 运行 `dexdump -d` 时 Windows 映射失败，改用 Python `ZipFile` 取出 `classes.dex` 再执行 `dexdump -d classes.dex`。偏移 `0e14cc` 直接调用 `a2.p.l`，`050900` 检查 `BootstrapMethodError`，未见 Android 7 的 SDK 保护。参见 [API 24 实测](api24.md)。

## 同一测试证书的最终四包

构建目录 `C:\Yezi08\final\`。双 ABI #4005 用于设备矩阵，#4004 用于系统覆盖升级，单 ABI 另列。四个文件均为 `com.yezi.mobile.test`，标签「叶子测试」，版本名 0.4.3，minSdk 24、targetSdk 36、compileSdk 36。仅覆盖本地测试签名。重新生成的包须改用当次证书指纹与摘要。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| test-4004.apk | 42,443,048 | `0a4c7d5eaaba5590d246fb2d786faf2469461cddd33705c8206641aea226b12f` |
| test-4005.apk | 42,443,048 | `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242` |
| arm64-4005.apk | 20,889,822 | `037086bef35c3728fd931275504caabeee02d5009d54974e793b8b06b0eef614` |
| x64-4005.apk | 22,880,475 | `22120fa9cb522bec0e23e7b83491a033f04cf97b088ec2b48fea1e8ceec411aa` |

仓库根运行[检查器](../../../apps/mobile/tests/check_apk.py)。`ANDROID_HOME`、`JAVA_HOME` 指向 SDK 与 JDK，使用同次构建的 Tauri 权限文件。单 ABI 两包由[构建脚本](../../../apps/mobile/tests/build_candidate.py)分别指定 `arm64-v8a` 和 `x86_64` 调用同一检查器。

```powershell
$old = 'C:\Yezi08\final\test-4004.apk'
$new = 'C:\Yezi08\final\test-4005.apk'
$cert = 'bc2ac254ff500718402c91d65a9ba0d7b1f921183c3329665e020fd1e94fb23a'
python -B apps/mobile/tests/check_apk.py $old arm64-v8a x86_64 --test-release --version-code 4004 --version-name 0.4.3 --cert-sha256 $cert --sha256 0a4c7d5eaaba5590d246fb2d786faf2469461cddd33705c8206641aea226b12f
python -B apps/mobile/tests/check_apk.py $new arm64-v8a x86_64 --test-release --version-code 4005 --version-name 0.4.3 --cert-sha256 $cert --sha256 ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242 --previous $old
```

- **通过**。四包均通过 `apksigner verify --verbose --print-certs` 和 `zipalign -c -P 16 4`。每包 1 位签名者，v2/v3 为 true，证书 SHA-256 均等于上方 `$cert`。对同一双 ABI #4005 分别用全零证书、全零文件摘要、仅声明 x86_64、拿自己作为前一版本，四次均按预期拒绝，退出码 1。
- **权限与组件**。`aapt2 dump badging` 与 `aapt2 dump xmltree --file AndroidManifest.xml` 核对最终清单。恰有 INTERNET、ACCESS_NETWORK_STATE、REQUEST_INSTALL_PACKAGES、REQUEST_DELETE_PACKAGES 和测试应用自己的 DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION。43 个具名查询与共享种子有效 Android 标识去重集合一致，无通配 intent、全量包或共享存储权限。备份与明文通信关闭，不可调试。启动 Activity 导出，AndroidX ProfileInstallReceiver 由 DUMP 权限保护。初始化 Provider 和安装回执接收器均私有。
- **资源与权限映射**。双 ABI #4005 共 460 个 ZIP 条目，`assets/` 只含 `tauri.conf.json`、`dexopt/baseline.prof` 和 `dexopt/baseline.profm`。五档 PNG、API 26 自适应资源与 1,582 个 DEX 类定义通过。只允许本地 Android 主窗口的 20 条命令。注册表、生成的授权集与各自 ELF 中的权限标识一致。两个 Release 目标的 Cargo 输出与 `gen/schemas` 下的 `acl-manifests.json`、`capabilities.json` 用 `Get-FileHash` 交叉核对，分别为 `480e5a415fa1710cce6cc1e138fd2a00fd4271adea7bd2309251ed7537acc17f`、`0837754b30047a9f1886d173de8d8f440d6ac931a7c4580c760370aeecae136e`。内置入口 `index.html`，CSP 与移动源码一致，禁用文件资源协议、无扩展配置或更新器产物。
- **原生库与 DEX**。用 `ZipFile` 解出并以 `hashlib.sha256` 比对。四包 `classes.dex` 摘要均为 `0a172590bb95686a0bc843da8248aad735629d33b7e8745ace3eb7320eafdc80`。#4004 与 #4005 的 `dexdump -d` 均在 `0e152c` 读取 SDK_INT，`0e1534` 在小于 26 时跳过对 `b0.c.l` 的调用。每种 ABI 只有 `libyezi_mobile.so`，跨包相同 ABI 摘要完全一致。ARM64 19,558,928 字节，x86_64 21,551,696 字节。NDK `llvm-readelf -W -d -l` 显示两者 LOAD 对齐均为 0x4000，只依赖 libandroid、libdl、liblog、libm 和 libc。
- **隐私检查范围**。四包逐条目未检出 PEM 私钥头、签名材料文件、Bun 程序、插件目录或桌面安装包。两个 ELF 都含[共享配置](../../../config/yezi.toml)的 `bun-windows-x64/bun.exe` 与 `latest-preview.json` 路径文本。依赖树、ZIP 资源、权限表与 ELF 命令检查均未发现相应可执行程序或入口。静态检查无法证明所有运行时请求与日志均不含隐私信息。
