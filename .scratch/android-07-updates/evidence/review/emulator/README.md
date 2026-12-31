# Android 07 隔离模拟器复验

2027-01-01，06 使用固定基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`，07 使用 `920eea82344fbd2b12f377c72dae4f4113c98a05`。Yezi03 只读覆盖层，Android 16 API 36 x86_64、WebView 133.0.6943.137、1080 × 2400、420 dpi，Emulator 36.4.9、adb 37。共 54 张设备截图。[47 个 WebView 视口](viewport.txt)主内容无横向溢出，可见按钮最小 44 × 44 CSS px，另有 7 张系统或样本画面。无获准 ARM64 真机，模拟器记录不计入真机验收。

## 隔离与复验

- adb 起初为空。只在专用测试 AVD 的副本操作。使用 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -port 5578`，所有设备操作均指定 `adb -s emulator-5578`。核对旧调试包和固定数据后移除旧测试壳。全程飞行模式、Wi-Fi 关闭、无对外路由。
- `python -B apps/mobile/tests/apk_samples.py <独立目录> --updates` 一次生成[五份样本](samples.txt)。#24、#25、#26 同签名，显示版本均为 2.5.0。#27 分别为异签同名与同签不同包名。仅测试 org.yezi.fixture 和 org.yezi.other。
- [构建检查](../build.txt)区分原样与回放调试包。回放副本的种子只追加 yezi/fixture，在 yezi-net 的进程内客户端添加临时 CA、禁用代理并将 github.com、api.github.com、mirror.fixture.invalid 解析到 127.0.0.1:18706。通过 `adb reverse tcp:18706 tcp:18706` 连接本机固定 HTTPS。测试文档派发 online 以允许手动检查。手机系统保持断网，未修改系统信任或真实账号。[请求记录](network.txt)。
- 通过 `adb shell input` 点击，`adb exec-out screencap -p` 留图。调试 WebView 读取实际命令、无障碍树和渲染状态。使用 `adb shell run-as com.yezi.mobile.debug sqlite3 files/yezi/yezi.db` 查看 apk_installs、apk_downloads、user_favorites。比对私有 install-inbox、pm path 与实际 base.apk 的 SHA-256。日志节选省略重复项，部分终端中文字转码异常的行采用同次 WebView 原始记录。

## 实测

1. **跨版本恢复**。06 通过自有项目[下载核验](06-download.png)、[安装确认](06-confirm.png)、[授权后再确认](06-consent.png)。在[系统页](06-system.png)回收 PID 2166，[系统页保留](06-reclaimed.png)。PID 2572 保存 2050188861 成功，库中仍为 active=1、installed=0。同签调试壳通过 `adb install -r` 覆盖到 07，冷开[恢复 #25](07-recovered.png)，复读仍只有一条成功记录。[原始回执](recovery.txt)。
2. **检查和离线**。[手动检查](07-found.png)只请求一次 releases/latest，下载数仍为 1。[无障碍树](07-found-ax.txt)的详情与更新按钮描述均含项目、#25、目标标签和待核对状态。[离线冷开](07-offline.png)禁用检查和更新，[缓存详情](07-cached.png)不发 GET。[503](07-failed.png)保留 v2.6.0 并显示未确认 1，[再检查](07-check-retry.png)恢复。检查本身没有请求二进制。
3. **逆序脚本有一条失败断言**。让较早 #25 的 HTTP 响应延迟，随后发起 #26 检查。脚本预设新 IPC 先完成、旧 IPC 后完成。实际旧 IPC 先结束，两次读取均为 v2.6.0。服务器先写出 #26，迟到的 #25 写入时连接已中止（WinError 10053）。[最终复读](07-late.png)保留 v2.6.0，下载仍 1 条。此次验证了取消旧请求后的状态，未在设备收到完整的迟到旧正文。回包与系统会话可控延迟另见[宿主回归](../host.txt)。[顺序和断言原文](upgrade.txt)。
4. **升级与打开**。从[详情](07-detail.png)主动[下载](07-download.png)，[确认页](07-confirm.png)区分 #25 与 #26。[系统取消](07-system.png)会话 1218355047 保留 #25，[滚动至重试](07-cancel-scrolled.png)后[重新确认](07-retry-system.png)。会话 1593584798 [成功](07-success.png)，[管理记录](07-upgraded.png)为 #26、Release 736。实际 APK 摘要与 26.apk 一致。点击启动进入 [org.yezi.fixture 的 Fixture](07-open.png)。
5. **有限查询和卸载**。[原样壳受限](07-restricted.png)仍显示 #26，[切回回放](07-restored.png)恢复。[取消系统卸载](07-cancel-uninstall-system.png)后[记录保留](07-kept.png)。[取消关联](07-unlink.png)后仍有[收藏](07-unlinked.png)和[重新下载入口](07-unlink-redownload.png)，包摘要不变。由收藏[明确关联](07-link.png)后，[前往系统](07-uninstall.png)并[确认卸载](07-uninstall-system.png)。[已移除](07-removed.png)后[再次下载](07-removed-redownload.png)同一资产，选择键不变，尝试 ID 不同，[核验通过](07-redownloaded.png)，系统会话仍为 3 条。见[数据库与尝试记录](package.txt)。
6. **拒绝和外部变更**。外部恢复 #26，再用真实 IPC 依次验证[同码、降级、异签与包名变体](rejections.txt)，均未新增会话，实装散列不变。外部[装入 #25](07-external.png)、[移除](07-external-removed.png)和[异签冲突](07-conflict.png)后回前台核对。[深色管理](07-dark.png)不显示危险操作，[横屏](07-landscape.png)可滚动，[系统返回](07-landscape-back.png)回列表。[浏览版](07-browse.png)无安装管理入口。
7. **连续核对**。保持样本缺席，从[已移除](07-hidden-start.png)切换到原样安装版，显示[查询受限](07-hidden-restricted.png)。恢复声明又显示[已移除](07-hidden-return.png)。外部装回同签 #25，[回前台确认](07-hidden-confirmed.png)并核实散列。卸载后[重新标为已移除](07-hidden-final.png)。[全程记录](transition.txt)保留上次签名与收藏。

[结束时](teardown.txt)无端口转发、样本或在线设备，回环服务与 AVD 已关闭，临时 TLS 私钥已移除。
