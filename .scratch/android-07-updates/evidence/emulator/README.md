# 07 隔离模拟器验收

2027-01-01，基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`，07 测试对象 `0a4b7c917e2b3181ff64707bb79b42d5c9f82e47`。仅本机专用 Yezi03 模拟器，Android 16 API 36 x86_64、WebView 133.0.6943.137、1080 × 2400、420 dpi。adb 37.0.0，Emulator 36.4.9.0。[构建参数](../README.md)及[APK 散列和最终权限](../build.txt)。

## 隔离与复验步骤

1. 初始 `adb devices -l` 为空。复制上轮专用 AVD 到独立目录，以 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578` 启动。以下 adb 操作均限定 `-s emulator-5578`。核对只读覆盖层内旧调试包散列、只有固定 LocalSend 详情、无收藏、无样本后移除旧测试壳。初步调试后清除本轮临时安装，从全新 06 回放壳开始正式记录。
2. `python -B apps/mobile/tests/apk_samples.py <独立目录> --updates`。一次生成 5 个无权限可启动样本，临时密钥不入库。[样本](samples.txt)的显示版本均为 2.5.0。24、25、26、variant 同签，conflict 异签。后两者均为 #27，variant 包名为 org.yezi.other，其余为 org.yezi.fixture。
3. 在仓库外分别按上述源码生成回放构建。仅回放副本在共享种子中追加 yezi/fixture，Android 标识为 org.yezi.fixture。在 `yezi-net/src/client_registry.rs` 为副本配置 no_proxy、回环解析和临时 CA，将 api.github.com、github.com 及 mirror.fixture.invalid 指向 127.0.0.1:18706，按安装版命令构建。无需修改系统信任、hosts 或项目仓库内的产品种子。复用上阶段专用 Cargo target，未复制大型编译缓存。
4. 设备保持飞行模式、Wi-Fi 关闭、无 IPv4 路由或 IPv6 默认路由。固定响应仅由 `adb reverse tcp:18706 tcp:18706` 连接本机 HTTPS，下载后 `adb reverse --remove tcp:18706`。回放服务向 `/repos/yezi/fixture` 返回公开仓固定信息，README 固定 404。`/releases/latest` 依次提供 v2.5.0 与 v2.6.0、Release 735 与 736、资产 125 与 126、文件 YeziFixture-universal.apk 与实际 SHA-256。负例按相同方式提供各自文件、标签及摘要。[HTTP 日志](network.txt)保留正式设备流程的 GET 路径与状态，包括一次摘要冲突夹具。
5. 使用调试 WebView 读取渲染及真实 IPC 快照。`browse_detail` 的 refresh 模式预热 06 固定详情。在 07 中仅向测试文档派发 online 事件，使飞行模式下可点联网检查，未接通外网。点击和滚动使用 `adb shell input`。截图用 `exec-out screencap -p`。用 `run-as com.yezi.mobile.debug sqlite3 files/yezi/yezi.db` 查询 `SELECT seq,active,installed FROM apk_installs` 与 `SELECT app_id FROM user_favorites`。对照 `files/yezi/install-inbox/*.json`、`apk_installs` 和 `sha256sum $(pm path org.yezi.fixture | cut -d: -f2)`。日志省略空行、重复读取及部分视口文字。

## 实测结果

**06 到 07**　06 从发现搜索进入详情，收藏自有项目、[下载核验](06-download.png)、[确认安装](06-confirm.png)、进入系统来源设置、[返回后重新确认](06-consent.png)。在[系统安装页](06-system.png)用 run-as 结束测试进程 3340，[确认页仍在](06-reclaimed.png)。点击系统安装，私有接收器 PID 3700 写入会话 902140054 的 success，数据库仍为 active=1、installed=0。[原始回执](recovery.txt)。用 `adb install -r` 将同签名调试壳覆盖到 07 回放版。启动自动[核对 #25](07-recovered.png)，原会话变为 0、1。重复读取仍只有一条记录，保留原收藏。

**检查、取消、升级、打开**　[检查](07-found.png)只发出一次 GET releases/latest，下载仍只有 1 条。[刷新详情](07-detail.png)后主动[下载](07-download.png)。[确认](07-confirm.png)展示同一显示版本和 #25 → #26。[系统更新](07-system.png)取消会话 497953115 后，[重试入口](07-cancel-scrolled.png)可用，原包散列和管理记录不变。重试会话 878489566 [成功](07-success.png)，[管理行](07-upgraded.png)为 #26，Release ID 为 736。已装文件与 26.apk 的 SHA-256 一致。从图标按钮[打开](07-open.png)进入 org.yezi.sample.Fixture，显示 2.5.0 #26。[检查请求、数据库与会话日志](upgrade.txt)。

**阻断**　保持 #26 已安装，通过真实 refresh、start_apk_download、preview_apk_install 和 install_apk 依次检查四份自有文件。[实测明细](rejections.txt)中同版本、降级和异签分别为 same_version、downgrade、signature。变体在归档核验即被 package_mismatch 阻断，后续请求 selection_changed。四组均只有原三条会话，实际包散列不变。

**可见性、关联与系统移除**　[状态与设备日志](package.txt)。覆盖到未声明测试包名的 07 原样安装版，[查询受限仍保留 #26](07-restricted.png)，切回回放壳[恢复确认](07-restored.png)。[管理页](07-manage.png)经[卸载意图确认](07-uninstall.png)到[系统页](07-uninstall-system.png)，取消后[保留包和记录](07-kept.png)。[取消关联](07-unlink.png)后[收藏仍在](07-unlinked.png)，设备包散列不变。由收藏进入详情，[明确确认项目和可见包](07-link.png)，来源变为[手动关联](07-linked.png)。再走系统卸载并确认，包路径消失，管理行标为[已移除](07-removed.png)，收藏仍在。

**外部变更与界面**　叶子在后台时用 adb install 安装同签名 #25，回到前台显示[实测版本](07-external.png)，后台执行 adb uninstall 后回前台显示[已移除](07-external-removed.png)。外部装入异签 #27，显示[身份不符](07-conflict.png)并保留 #25，[深色弹层](07-dark.png)不提供打开和卸载。[横屏](07-landscape.png)内容可滚动，系统[返回列表](07-landscape-back.png)。移除冲突样本后[重新核对](07-rechecked.png)。切到[浏览版](07-browse.png)无管理入口，快照 disabled，收藏可读。对照 [Tauri Demo](../browser/README.md)，移动行保留图标、版本层级、品牌色箭头和更多操作，弹层与底栏适配触控。[视口测量](viewport.txt)涵盖 29 个 WebView 画面，主内容宽度无溢出，所测可见按钮最小 44 × 44 CSS px。另有 5 张系统或自有样本画面。

## 调试记录与限制

- 06 仓库外构建脚本的归档变量校验失败，沿用已生成 APK，单独运行 check_apk.py 与 apksigner 核验。系统取消后重试按钮在当前视口下方，坐标脚本停止，滚动到可见位置后继续。切壳时一次独立调试读取正遇 WebView 重建，待冷开后读到正确状态。
- 首轮异签样本名触发了旧回放脚本的冲突校验文件，核心提前报 digest_conflict。分开校验文件和异签场景，服务只返回该样本真实摘要，重跑四组通过。没有改动产品的校验判断。
- 最终确认没有 adb 正反向端口映射，停止回环服务、删除本轮临时 TLS 私钥，关闭模拟器。首次退出检查仍在结束进程，复查列表为空。无获准的 ARM64 真机，模拟器结果不替代真机。换仓走核心固定响应及浏览器弹层测试，没有在设备回放中切换真实仓库。
