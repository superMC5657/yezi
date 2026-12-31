# Android 06 · 隔离模拟器复验

2027-01-01，开发分支 `dev-android`。固定基线 `7ac3a03e6217cb4f107684a07ef9a386f1e21aa1`，测试对象 `ef23c43e6a06a920ac29239ffb53943d1f11b27b`。

## 隔离与复验

- Windows 10 x64，Emulator 36.4.9.0，WHPX，adb 37.0.0，Python 3.13.0，Node 24.14.0，OpenJDK 24.0.2，Build Tools 36.0.0。初始 `adb devices -l` 为空。复制 Yezi03 专用 AVD，使用独立 ANDROID_AVD_HOME、ANDROID_USER_HOME，启动参数 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。仅使用 emulator-5578，Android 16 API 36 x86_64，WebView 133.0.6943.137，1080 × 2400，420 dpi。核对 03 旧包散列、仅 LocalSend 固定详情和空收藏后，仅在一次性覆盖层卸载该调试包。
- 复用两份 `python apps/mobile/tests/apk_samples.py <独立目录> --mib 4` 生成的自有样本。用 `aapt2 dump permissions`、`aapt2 dump badging`、`apksigner verify --verbose --print-certs` 和 `Get-FileHash` 复查。[两个样本](samples.txt)均为 org.yezi.fixture 2.5.0 #25，4,202,898 字节，无权限，签名不同。仅安装测试壳和自有样本。
- 在仓库外单独构建回放 APK。仅该副本向种子追加 yezi/fixture，向 yezi-net 的 client_registry.rs 添加进程内地址解析与临时 CA。api.github.com、github.com 和 mirror.fixture.invalid 映射为 127.0.0.1:18706。未修改 hosts、系统信任或用户设置。设备飞行模式，Wi-Fi 关闭，无 IPv4 路由及 IPv6 默认路由。仅固定响应时使用 `adb -s emulator-5578 reverse tcp:18706 tcp:18706`。每次完成下载即执行 `reverse --remove tcp:18706`，在连回环都已断开的条件下完成授权、系统操作、核对与恢复。[请求记录](https.txt)中 README 404 为预设，并发请求的首段输出有交叠，后附完整 HTTP 状态日志。
- 在调试 WebView 用真实 `browse_detail` 的 refresh 模式预热缓存。LocalSend 使用仓库发布语料，回放补固定资产 ID、下载路径，仅验证[搜索](local-search.png)、[详情](local-detail.png)和[来源与选择](final-local.txt)，未下载或安装。样本使用 [Release 733](final-refresh.txt) 和资产 123，缺摘要组无 digest，核验组提供候选实际 SHA-256。
- 操作用 `adb -s emulator-5578 shell input`，截图用 `exec-out screencap -p`。通过真实 `apk_installs`、`apk_downloads`、`dumpsys package`、`run-as com.yezi.mobile.debug` 读取状态。SQLite 查询为 `SELECT seq,attempt_id,install_id,active,installed FROM apk_installs`，原生回执来自 `files/yezi/install-inbox/*.json`。日志省略空行、重复回执、部分坐标和无关首页文字，系统安装路径缩写。

## 结果

1. **确认与取消通过**　[未校验](final-risk.png)要求另行勾选。查看[授权用途](final-explain.png)后主动进入[系统设置](final-settings.png)。[拒绝](final-reject.png)、[授权后返回](final-returned.png)、[转横屏](final-landscape.png)均为零安装尝试。直接调用未勾选风险的请求返回 unverified。重新勾选后连续两次触控，仅一个[系统会话](final-system.png) 2057104804，pending 时 active=1、installed=0。[取消](final-cancel.png)后两者均为 0。详见[授权、取消和冲突](consent.txt)。
2. **换包阻断通过**　重新确认前在已打开的弹层下将本次测试文件的首字节置零，大小不变。SHA-256 从 7fa1b7f8…cef65 变为 fae2480c…27c9a。[阻断并清理](changed.png)后仅有原取消记录，私有目录为空。重新接通固定摘要回放，刷新详情并经真实下载命令取得核验通过的同一候选，再撤销回环。
3. **签名冲突和撤权通过**　另装同名异签样本。系统会话 35527395 [返回冲突](conflict-confirmed.png)，[无成功记录](conflict.txt)，原包散列 8d8a8dd3…40fa0 未变。测试者核对散列后手动移除自有冲突样本。在系统设置撤回来源授权，调试进程重建后进入「我的 → 下载任务」，重试[需再次授权](revoked-ask.png)。[授权返回](regranted.png)仍为两条非成功终态，手动确认才产生新会话。
4. **回收过程**　在系统安装页用 `run-as com.yezi.mobile.debug kill -9 3279` 结束本次被测调试进程。确认 pidof 为空且[系统页仍在](final-reclaimed.png)。点系统安装，接收器 PID 3607 将会话 972698339 的 success 回执写入私有目录，SQLite 中 active=1、installed=0。系统实际安装者为 com.yezi.mobile.debug，版本 2.5.0 #25，base.apk 散列与确认时的候选一致。[回收与核对记录](recovery.txt)。
5. **重新查询与幂等恢复通过**　使用 `adb -s emulator-5578 install -r <apk>` 切换同签名调试壳，保留同一数据。[浏览版](clean-browse-tasks.png)不消费回执，enabled=false。[原样安装版](clean-x86_64-tasks.png)未声明样本包名，显示待确认。[重新查询](clean-restricted.txt)后仍无成功记录或新会话。切回可见样本的回放版，[原会话](clean-complete.txt)转为[核对成功](clean-complete.png)，重复查询仍只有第三行 0|1。[我的应用](clean-replay-mine.png)显示 2.5.0 #25，与实际包信息相符。
6. **深色完整流程通过**　另起一组空白测试数据，从[发现搜索](journey-search.png)进入[详情](journey-detail.png)，点[下载并核验](journey-download.png)，断开回环后[确认目标](journey-confirm.png)。[授权返回](journey-return.png)仍需手动确认。[系统安装](journey-system.png)会话 1044412683 在前台 PID 4370 [核对成功](journey-success.png)。签名证书和文件散列与样本一致。回桌面后用 `am kill com.yezi.mobile.debug` 结束后台进程，[冷开](journey-restart.png) PID 4826 仅一条 2.5.0 #25。离线从「我的应用」进入[详情](mine-detail.png)，系统[返回我的](mine-back.png)仍是一条。[安装、回执和版本](journey.txt)。
7. **目视与测量通过**　对照同轮 Tauri 桌面 Demo 深浅主题，手机弹层保留中性灰遮罩、圆角、键值区与主次按钮。横屏可见滚动区域和固定页脚。未勾选风险时确认键禁用。系统设置与安装界面由 Android 绘制。29 张截图含 4 张系统画面，25 个 [WebView 画面](viewport.txt)的主内容区无横向溢出，测得控件高度至少 44 CSS px。

### 调试壳 SHA-256

| x86_64 APK | SHA-256 |
| --- | --- |
| 回放 | `029630d7e9cf97ccee4d3acb067caad098c100a8254ba257e369fc0b9e98f5c8` |
| 浏览 | `933f73e92614d1bfee38544e2ece1ad790b9d89a595a370a9daebcedc271031a` |
| 原样安装 | `eaa046904613a43d508a58e7f676cc3f38135d068aba73ffcb3016638d7e8d09` |

原样安装版和浏览版在使用前检查 libyezi_mobile.so 均无回放 CA、测试地址、专用样本包名和应用名。回放版四项均命中。

## 验证边界

以上为隔离模拟器实测。无获准使用的专用 ARM64 真机，未跑 API 24–25、TalkBack 语音、物理满盘、企业设备策略或开发者验证拒绝。未向外部服务发起请求，未发布。汇总脚本初次遇换行转义错误，修正后从原始截图和日志生成证据。[结束时](teardown.txt)已确认端口映射为空，停止回环服务、删除本轮临时服务私钥并关闭专用模拟器，`adb devices -l` 为空。
