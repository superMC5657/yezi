# 受管应用与请求记录

2027-01-01，Windows 10 x64，Android 16 API 36 x86_64，WebView 133，Yezi03 只读覆盖层。adb 37，NDK r29，Rust 1.101.0，OpenJDK 24.0.2，Tauri CLI 2.11.4。以下是隔离回放，不能代替原样候选联网验收。

## 测试条件

- 以 `git archive 474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8` 建立独立副本，按 [07 回放方法](../../../android-07-updates/evidence/review/emulator/README.md) 只在副本种子添加 `yezi/fixture` → `org.yezi.fixture`，为客户端注入临时 CA，禁用代理，限定相关服务解析到本机。`pnpm install --offline --frozen-lockfile --ignore-scripts`，在副本 apps/mobile 执行 `pnpm exec tauri android build --debug --apk --target x86_64`。调试包 `C:\Yezi08\replay.apk` 的 SHA-256 为 `eeea4aed50b78ba7c617e7ecb4c9939f4640f406fd85b357b5ac6b0400256454`。API 24 用[修复回放](../api24.md)另验。
- `python -B apps/mobile/tests/apk_samples.py C:\Yezi08\samples --updates` 一次生成[五个样本与测试证书](samples.txt)。所有设备操作只对 `adb -s emulator-5578`。初始飞行模式，无 IPv4 路由和 IPv6 默认路由。仅在测试请求时 `reverse tcp:18706 tcp:18706` 到 127.0.0.1 上的 HTTPS 服务。服务通过固定 Release 的 digest 绑定真实样本。使用 input、exec-out screencap、调试 WebView、run-as、sqlite3、pm path 和 sha256sum 比对操作与持久化结果。只对回放文档显式刷新样本详情、派发 online 或调用测试命令。设备未接入公共网络。

## 实测结果

1. 从发现搜索并收藏 [Yezi Fixture](choice.png)，选择通用 APK。对[慢速流](slow.png)取消得到[已取消](cancel.png)，截断响应得到[传输失败](drop.png)，更改正文首字节得到[摘要不符](mismatch.png)。三次 `du -ak files/yezi/apk-downloads` 均只剩 8 KiB 空目录，安装记录 0。重试后[官方摘要匹配](download.png)，私有目录 4132 KiB。
2. [确认](confirm.png)后进入[系统设置](denied.png)，不授权返回[未提交](refused.png)。再授权后[需再次确认](consent.png)。系统页面回收测试进程 2209，[系统仍可确认](reclaimed.png)。接收器进程 2784 保存会话 1037271326 的成功回执，此时数据库 active=1、installed=0。重开[恢复 #25](07-recovered.png)，反复读只有一条。
3. [手动检查](07-found.png)只请求 releases/latest，显示 v2.6.0 待核对。复用 07 脚本时断言下载表仅一行失败，本轮之前有三次取消或失败。核对后用 `select count(*),count(task_json),max(seq) from apk_downloads` 重测，检查前后都是 4、1、4，只有一条当前任务。下载 #26 后[系统取消](07-system.png)会话 1098847701 [保留 #25](07-cancel.png)。重试会话 1375703160 [升至 #26](07-upgraded.png)，显示版本均为 2.5.0，实装摘要与 #26 一致，[启动自有样本](07-open.png)。
4. [取消系统卸载](07-kept.png)保留记录，取消关联后文件与收藏仍在。手动关联、[确认卸载](07-removed.png)后收藏仍在。[同一资产重下](07-redownloaded.png)尝试变化，未新建会话。外部重装 #26，再逐个检查同码、降级、异签、异名，原安装散列不变，会话始终 3 条。异名在下载阶段被 package_mismatch 拦截。见[实际回执及拒绝结果](install.txt)与[应用日志节选](events.txt)。
5. [服务端请求](network.txt)共 30 次 GET，包括项目、README（固定返回 404）、发布元数据及样本文件。未见非 GET 请求、已装包列表、凭据或上传正文。回放日志中目录同步失败符合断网环境。此观察只覆盖固定样本和接入回环的请求，无法证明所有外部服务的线上行为。
