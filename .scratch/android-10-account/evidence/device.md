# Android 10 设备端证据

2027-01-01，Windows x64。固定基线 `1cf77df7`，设备测试代码 `71981d428731571088cce4ba35f23a8e38b11caf`。原样调试包与只改变 HTTP 客户端的回放包分列。每次用 `adb -s emulator-5594 install -r` 在本轮专用 AVD 上覆盖安装，读取 `pm path` 返回的 base.apk 校验 SHA-256。外部网络不可用，未用真实 GitHub 账号。以下截图由 `exec-out screencap -p` 取得，仅在工作树本地留存，附[截图摘要](device/sha256.txt)。

## 隔离与复跑

- 新 AVD Y10A36，AOSP API 36 default x86_64，WebView 133.0.6943.137，1080×2400、420 dpi。沿用 09A Pixel 6 的配置参数，新建数据目录。启动参数见本机 `C:/Y10device/emu.ps1`。运行前核对 AVD 名、飞行模式 1、无默认网络和空 IP 路由。Wi-Fi 与移动数据均关闭。仅在回放时做本机 TCP 18860 同端口的 adb reverse。
- 本机 `C:/Y10device`，Python 3.13。用 `cert.py` 生成临时测试根与叶证书，根私钥只在内存。对 `C:/Y10/replay` 导出副本执行 `patch.py`，仅在 yezi-net 的 client_registry.rs 注入测试根，关闭代理，将 github.com、api.github.com 和 avatars.githubusercontent.com 定向到设备回环 18860。未更改系统证书。服务 `local.py` 只监听主机回环。对设备码、令牌、资料、配额和头像返回固定情境，凭据每轮随机生成。未匹配路径返回 404。
- 运行 `python -B -u journey.py replay install`，再运行 `python -B -u failure.py replay install`。浏览版将 install 改为 browse。移除本机端口映射后运行 `python -B -u journey.py product install` 与 `python -B -u journey.py product browse`。使用 d.py 的调试 WebView 接口操作真实应用按钮、查询投影，通过系统输入和返回键检查键盘及外部浏览器。界面设置使用现有 save_appearance 写入后冷启。安装版中文浅色、14、100%，浏览版英文深色、16、150%。系统浏览器和键盘使用 AOSP 默认语言与外观。
- 等待状态截图前将独立用户码节点替换为等宽的 XXXX-XXXX，确认替换前后节点尺寸相同且文本无水平溢出。复制由应用调用原生桥，从核心取当前码，未从替换后的页面取值。模拟令牌及设备码均带专用匹配前缀。每次核对在内存扫描当前 PID 的 logcat、应用私有 files/yezi/logs 和 Web Storage、history.state 的模拟凭据标记与用户码模式，只输出字节数或结论。

## 双渠道回放观测

| 观测 | 安装版 | 浏览版 |
| --- | --- | --- |
| `get_startup_snapshot` 安装能力、已装查询、卸载 | source、是、是 | unsupported、否、否 |
| 点击获取三次，服务端首次接收 start 次数 | 1 | 1 |
| interval 为 1 秒，服务端首次要求 slow_down，前两次 poll 间隔 | 6.183 秒 | 6.139 秒 |
| 等待时旋转，视口宽高 | 412×818 → 818×388 → 412×818 | 同左 |
| 等待时重载文档，原进程和尝试 | PID 2920、尝试 4 | PID 4651、尝试 4 |
| 结束进程后冷启 | PID 3515，提示中断 | PID 4952，提示中断 |
| 取消后和再次登录后均回到同一详情 | cutwire-studios/drift | chen08209/flclash |

- 在新模拟器临时停用 org.chromium.webview_shell，点击打开，显示失败和手动入口。重新启用后，复制收到成功回执，连续两次调起 WebView Browser 并系统返回，尝试编号未变。浏览器离线，未提交验证码。服务端返回拒绝后入口恢复，旧复制动作拒绝。新授权设置 4 秒本地期限，过期后等待和用户码消失。下一次模拟连续断开连接，第十次停止轮询。重新获取后重载文档及终止进程，观察见上表。
- 从详情先匿名收藏，打开登录说明后系统返回，再发起登录。模拟 B 的首次授权响应延后 5 秒，取消后立即改用 A，晚到的 B 结果未改写身份。A 即 Account-Alpha，首次配额余量 1001。我的和设置均显示同一账号。分别去掉用户和组织授权，刷新后观察重新授权提示，取消仍保留 A。模拟资料请求 HTTP 503，保留 A 并提示暂时离线。
- 从设置刷新 A，服务端把 401 延后 5 秒，随即登录 B。B 即 Account-Bravo-With-A-Very-Long-Name-29，配额余量变为 2002。两账号均返回对应头像数据，等到旧 401 到达，再核实 B 身份、权限和余量均保持。手动退出后身份和配额清空，原详情仍在本地收藏。再登录 A 并冷启，身份和配额恢复。对 A 返回 401，进入过期状态。刷新后 `yezi://account-changed` 累计 1 次。重新授权 B、退出，OAuth 令牌、快照和未决标记的非空行数为 0。
- 本地故障注入只在本轮独立 AVD 的调试包私有 SQLite 执行。非法 Client ID 没有发出申请。使用自定义 Client ID 获取并轮询，事务内写入用户快照时用临时触发器中止，令牌与用户均未写入，账号仍匿名。移除触发器、清空覆盖项，按默认 Client ID 重新登录。将本轮模拟账号的快照置为无效内容，离线冷启，提示读取失败，仍可退出。未注入系统磁盘耗尽。

首次运行浏览版时，脚本只等账号为 signed_in，在换号尚未完成时仍读到 A，断言失败。改为核对登录身份、代次和流程已结束。在同一轮延迟 401 之后重读两次，均为 B、代次 3、idle、配额 2002，A 为代次 2。从该场景继续执行，两个渠道均通过后续步骤。未将首次过早断言计作通过。

时序与日志节选见[脱敏观测](device/observations.txt)。其中授权服务时间为主机单调时钟秒数，start 和 poll 旁的数字为请求所属的尝试序号，跨进程递增。服务不记录请求头、请求体或完整 URL。

## 原样包、键盘与窄屏

- 两个原样包均经我的和设置打开同一未登录账号，录入模拟公开 Client ID，断网时请求失败，保留自定义设置。切到项目页登录说明，取消后分别回到 team-spotube/spotube 和 openrct2/openrct2，匿名收藏仍可读。清空 Client ID 后重试，确认两版均恢复默认。未向真实服务发出可达的请求。
- 首次安装版显示输入法已激活，IME 的上下边界却同为 2400，虚拟键盘没有占据屏幕。这次不计键盘通过。将本 AVD 的 `show_ime_with_hard_keyboard` 置 1，浏览版和补测安装版都实测 LatinIME 软键盘。坐标取自状态栏与输入框中心，用 input tap 聚焦后输入，IME 上缘 1499 物理像素。视口 412×818 缩至 412×523，安装版输入框底边约 341、浏览版约 340 CSS 像素，均位于可见区。系统返回先收起键盘，账号仍打开。
- 另在浏览版回放包运行 `narrow.py replay browse`，临时用 `wm size 840x1745`，实际 WebView 320×582、字号 16、界面缩放 150%。中文浅色与英文深色均可单行读全用户码，节点 clientWidth 与 scrollWidth 均为 145。我的和换号页的长用户名允许折行，弹窗可滚到退出入口。第一次英文截图时，3.8 秒的登录成功提示短暂遮住了退出按钮下缘。复跑等提示消失后检查按钮中心命中，再用系统触控执行退出。

## 限制与清理

本页仅记录 API 36 模拟器。模拟的是授权、用户、头像、配额和网络响应，本地存储故障来自测试注入。没有使用真实 OAuth 账号，未测真机、厂商浏览器或真实系统内存回收。日志检查只覆盖采样时能读取的内容，未将其外推到系统全部日志。结束时确认账号匿名、屏幕尺寸复原，已移除这台 AVD 的转发、停止临时服务并关闭 AVD，删除临时叶证书私钥。复跑需要重新签发临时证书，并用新的测试根重建回放包。

## 原样调试包截图

| 场景 | 安装版，中文浅色 | 浏览版，英文深色 |
|---|---|---|
| 我的 | [mine](device/product-install-mine.png) | [mine](device/product-browse-mine.png) |
| 设置 | [settings](device/product-install-settings.png) | [settings](device/product-browse-settings.png) |
| 匿名用户 | [anonymous](device/product-install-anonymous.png) | [anonymous](device/product-browse-anonymous.png) |
| 自定义 Client ID 和软键盘 | [ime](device/product-install-ime.png) | [ime](device/product-browse-ime.png) |
| 未联网获取用户码 | [offline](device/product-install-offline.png) | [offline](device/product-browse-offline.png) |
| 项目登录目的 | [project](device/product-install-project.png) | [project](device/product-browse-project.png) |

## 固定响应回放截图

| 场景 | 安装版，中文浅色 | 浏览版，英文深色 |
|---|---|---|
| 等待授权（码已替换） | [code](device/replay-install-code.png) | [code](device/replay-browse-code.png) |
| 浏览器不可用（码已替换） | [manual](device/replay-install-manual.png) | [manual](device/replay-browse-manual.png) |
| 启动系统浏览器（无网络） | [browser](device/replay-install-browser.png) | [browser](device/replay-browse-browser.png) |
| 拒绝授权 | [denied](device/replay-install-denied.png) | [denied](device/replay-browse-denied.png) |
| 超过本地期限 | [expired](device/replay-install-expired.png) | [expired](device/replay-browse-expired.png) |
| 连续断网十次 | [network](device/replay-install-network.png) | [network](device/replay-browse-network.png) |
| 进程终止后重进 | [interrupted](device/replay-install-interrupted.png) | [interrupted](device/replay-browse-interrupted.png) |
| 详情登录目的 | [project](device/replay-install-project.png) | [project](device/replay-browse-project.png) |
| 登录后返回详情 | [returned](device/replay-install-returned.png) | [returned](device/replay-browse-returned.png) |
| 我的 · A | [mine-a](device/replay-install-mine-a.png) | [mine-a](device/replay-browse-mine-a.png) |
| 设置 · A | [settings-a](device/replay-install-settings-a.png) | [settings-a](device/replay-browse-settings-a.png) |
| 缺用户授权 | [no-user](device/replay-install-no-user.png) | [no-user](device/replay-browse-no-user.png) |
| 缺组织授权 | [no-org](device/replay-install-no-org.png) | [no-org](device/replay-browse-no-org.png) |
| 暂时无法核实身份 | [offline](device/replay-install-offline.png) | [offline](device/replay-browse-offline.png) |
| 换至 B | [settings-b](device/replay-install-settings-b.png) | [settings-b](device/replay-browse-settings-b.png) |
| B 长用户名 | [long-b](device/replay-install-long-b.png) | [long-b](device/replay-browse-long-b.png) |
| 退出入口 | [exit-b](device/replay-install-exit-b.png) | [exit-b](device/replay-browse-exit-b.png) |
| 退出后 | [signed-out](device/replay-install-signed-out.png) | [signed-out](device/replay-browse-signed-out.png) |
| 冷启恢复 A | [restored](device/replay-install-restored.png) | [restored](device/replay-browse-restored.png) |
| 401 失效 | [401](device/replay-install-401.png) | [401](device/replay-browse-401.png) |
| 无效 Client ID | [invalid](device/replay-install-invalid.png) | [invalid](device/replay-browse-invalid.png) |
| 本机事务失败 | [storage](device/replay-install-storage.png) | [storage](device/replay-browse-storage.png) |
| 快照损坏与离线 | [unavailable](device/replay-install-unavailable.png) | [unavailable](device/replay-browse-unavailable.png) |

## 320×582 视口，浏览版回放

| 场景 | 中文浅色 | 英文深色 |
|---|---|---|
| 等待授权（码已替换） | [zh-CN](device/narrow-zh-CN-code.png) | [en-US](device/narrow-en-US-code.png) |
| 我的 | [zh-CN](device/narrow-zh-CN-mine.png) | [en-US](device/narrow-en-US-mine.png) |
| 换号 | [zh-CN](device/narrow-zh-CN-switch.png) | [en-US](device/narrow-en-US-switch.png) |
| 退出入口 | [zh-CN](device/narrow-zh-CN-exit.png) | [en-US](device/narrow-en-US-exit.png) |
