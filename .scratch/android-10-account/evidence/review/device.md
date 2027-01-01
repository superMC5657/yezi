# Android 09A + 10 · 设备集成复验

[复验总览](README.md) · [脱敏记录](device-observations.txt) · [本地截图](#模拟器截图本机留存)

## 复现条件

2027-01-01，产品提交 23c6bc98a5183b3420099bb78311909f7886095c，Windows x64，工作目录 C:/Y10RD。APK 取自 C:/Y10R，每次安装或覆盖后用 pm path 读取 com.yezi.mobile.debug 的 base.apk，与本机文件的 SHA-256 比对。两个原样包各含 arm64-v8a 和 x86_64，设备只运行 x86_64。两个回放包只含 x86_64。安装版、浏览版共用同一调试身份。所有设备使用本轮空白数据目录，只继承开发 AVD 的 config.ini。独立 ANDROID_USER_HOME、ANDROID_AVD_HOME 和临时目录。无真实账号、无可达外网，不提交任何真实授权或远端写入。

- AOSP API 24，Y10RD24，emulator-5592，1080×1920、420 dpi。原厂 WebView 52.0.2743.100 本轮未启动叶子，按 [08 的方法](../../../android-08-release/evidence/api24.md)更新至 113.0.5672.136。更新包 C:/Y10RD/webview.apk 的 SHA-256 为 409a16424ec3cf8889bdd0f422b372a4d35a3b55cb46e2e323137c9fba6195e0。原样包验收时设置 wm size 840x1491、系统 font_scale 1.4。
- AOSP API 36，Y10RD36，emulator-5590，1080×2400、420 dpi，WebView 133.0.6943.137。系统开启 show_ime_with_hard_keyboard，禁止自动旋转，横竖屏切换使用 user_rotation。另用独立 Y10RB36，emulator-5594 运行自有样本。
- 启动命令见 C:/Y10RD/{emu24,emu,emuB}.ps1。参数含 -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -dns-server 127.0.0.1。adb -s 逐台限定，核对 emu avd name、Accounts: 0、飞行模式 1、无默认网络、无 IPv4 和 IPv6 默认路由。24 不允许 shell 广播切飞行模式，初次仍有 Wi-Fi 路由，未运行产品。改由快捷面板切换并核实断网。36 启动初期 adb 处于 offline，等待 sys.boot_completed 后再检查。
- 通过调试 WebView 读取实际界面状态、滚动位置和命令投影，配合系统输入、返回及浏览器操作。PNG 由 adb exec-out screencap -p 留存。凡有模拟用户码的应用画面，截图前仅将该独立文本节点替换为 XXXX-XXXX 并核对尺寸未变、无水平溢出。未读取系统剪贴板内容，复制和打开使用核心当前尝试。测试检查 Web Storage、history.state、当前 PID 的 logcat 及应用私有日志中是否出现本轮模拟凭据前缀或用户码模式，仅保留结论及长度。

## 本地回放边界

对同一提交独立导出的 C:/Y10R/replay 副本执行 python -B C:/Y10RD/patch.py。仅此副本的 yezi-net client_registry.rs 禁用代理、加载临时根并将 github.com、api.github.com、avatars.githubusercontent.com 定向设备回环 18862。另给此副本的 assets/data/catalog.json 追加自有 Android 测试项 yezi/fixture（org.yezi.fixture），使安装版可核对样本。主机 server.ps1 运行 local.py，仅监听 127.0.0.1:18862。各台 AVD 只在回放时 adb reverse tcp:18862 tcp:18862。未更改主机或 Android 的系统信任。设备码及令牌用随机测试值，账号资料、配额、头像、发行信息和 APK 通过本地 HTTPS 响应模拟。系统键盘、外部浏览器、安装器、设置、包管理及本机数据均在模拟器运行。复跑时用 cert.py 重新生成测试根与临时叶证书，再重新打包两版回放 APK。

## 双 ABI 原样包

从 C:/Y10RD 依次对 install、browse 执行 run24.ps1 和 run36.ps1，分别运行 avd24.py、journey24.py 以及 journey.py product、platform09.py。账号验证时安装版用中文浅色，浏览版用英文深色。账号页在 24 为 14 号和 100%，36 的安装版为 14 号和 100%、浏览版为 16 号和 150%。两台设备均先安装后浏览覆盖，未设置 adb reverse。

| 项目 | 安装版 | 浏览版 |
| --- | --- | --- |
| API 24 · 安装方式 / 已装查询 / 卸载 | global / 有 / 有 | unsupported / 无 / 无 |
| API 36 · 安装方式 / 已装查询 / 卸载 | source / 有 / 有 | unsupported / 无 / 无 |
| API 24 · 离线重试后取消，项目和滚动值保持 | Mindustry，30.86 | DevilutionX，30.86 |
| API 36 · 取消后仍在同一项目，本地收藏保留 | brave/brave-browser | libretro/retroarch |
| API 36 · 软键盘打开后输入框底边 / 视口高（CSS px） | 353.48 / 548 | 509.45 / 548 |
| API 36 · 旋转、切后台、WebView 重载 | PID 3125，代次 2→7 | PID 4189，代次 2→7 |

- 两个版本在 24 与 36 均有设备信息、APK 下载、复制及打开验证页能力。加载我的、设置与项目，打开账号页。24 系统触控和输入后，WebView 320×496 缩至 320×250，先收键盘再继续。安装版清空演示 ID，浏览版保留演示 ID，断网时分别重试，尝试 1→2，旧复制和打开均拒绝。36 系统输入键盘上缘 1499 px，视口 412×843 缩至 412×548，返回先收键盘。三击获取失败保留自定义 ID，两版清空后均恢复默认。未向外部站点发送可达请求。
- 36 的 platform09.py 改用英文深色、字号 14、缩放 100%。给启动命令附加平台、渠道和安装参数，能力不变。未进入授权回查前直接读均 unavailable。浏览版实测预览、关联、管理、设置、授权、检查更新均 unavailable，安装 stale，安装表前后均 0，应用仍在前台。安装管理只在安装版可见。
- 两版均将本机代理依次设为模拟回环、非法地址再清空，依次为 system、unavailable、direct，界面提示回退直连且不显示地址，当前镜像不变。系统返回按说明→设备页→首页关闭。横屏 867×388，旋转、前后台往返及 WebView 重载的事件监听计数各自相同，账号监听均 1。发现页加载 40 行，输入无匹配的 Review09A，返回恢复 40 行、列表高 2668 和滚动值 1941.33。再次搜索、切到我的、设置、返回我的再切回发现保留搜索词，从我的系统返回首页。
- 锚点分开验证。首次用脚本 click() 进入账号，读值为空。安装版 anchor.py 在脚本 focus() 后等待 network 超时。随后 focus-*.log 的初始值已经是 network，不能证明发生切换。另用 Y10RB36 重装两版原样，resetprobe.py 对每种输入单独写 appearance 后冷启、读回初值。系统 input tap 打开账号后两版均切为 network，系统返回、重新进设置仍为 network。仅调用脚本 focus() 时按钮取得焦点但两版仍为 appearance，先用系统 TAB 再聚焦则读到 network。keyboard.py 再次从 appearance 冷启，仅连续使用系统 TAB，安装 5 次、浏览 6 次，分别聚焦到账号入口并保存 network。脚本单独聚焦的差异保留记录。

## API 36 本地账号模拟

依次执行 runreplay.ps1 install、runreplay.ps1 browse。两个渠道均在真实调试 WebView 上运行 journey.py replay 和 failure.py replay，服务端 mode 文件控制响应。安装版中文浅色、100%、14，浏览版英文深色、150%、16。

- 从我的发起登录，模拟取码延后 5 秒，系统返回，在原响应抵达后验证仍 idle、没有用户码和轮询。每次获取连点 3 次只增加 1 次 start。模拟 interval 1 秒，服务端返回 slow_down 后，两次轮询间隔安装版 6.067 秒、浏览版 6.039 秒。等待中横竖屏切换未改变尝试。临时停用系统 WebView Browser 时显示手动地址，恢复后复制回执改变无障碍名称和图标，按钮可见文字不变，图标复位。外部浏览器离线两次打开和返回都保留同一尝试，未提交授权。
- 两渠道模拟拒绝、4 秒本地过期，旧复制动作拒绝，等待状态消失。模拟连续断开 10 次，停止轮询后又等待 2 秒，确认没有第 11 次，保留当前未过期的用户码和地址，提供重新获取，不再显示打开按钮。下次重新获取后重载文档，原进程与尝试 5 保持，系统强制停止再冷启提示中断，旧复制动作拒绝。安装版 PID 5030→5349，浏览版 PID 6054→6368。
- 匿名收藏后从详情发起登录，取消、再次进入并成功登录均回到同一详情，分别为 localsend/localsend、anuken/mindustry。先将 B 的授权推迟 5 秒，取消后立刻以 A 登录，迟到结果不覆盖 A。我的与设置显示相同用户名及头像。分别缺 user、read:org 后可重新授权，取消仍为 A。资料请求 503 提示离线，A 身份保留。
- 在本机模拟器调试包私有 SQLite 加临时触发器，拒绝写入 B 的用户快照，两个版本都显示存储失败，读回的资料仍为 A、代次 2、余量 1001。移除触发器，刷新 A 时让 401 延后 5 秒，同时登录 B。身份、头像和配额变为 B、代次 3、余量 2002。迟到 401 返回后复读仍为 B。主动退出身份与配额清空，本地收藏仍在。重登 A，冷启恢复头像和配额。当前 A 收到 401 后再次刷新，失效事件累计 1 次。重登 B，再退出，账号令牌、用户快照和未决标记的非空记录数为 0。
- 本机故障注入均为此 AVD 的调试包私有数据。非法 Client ID 被拒、未发起申请。自定义 ID 模拟登录时，临时 SQLite 触发器使快照写入失败，匿名状态保持，令牌及用户均未写入。移除触发器并恢复默认 ID，登录 A 后使本轮虚拟资料损坏，离线冷启有读取失败提示，仍能退出。两版登录、等待、退出与故障分支的日志及 Web 存储抽样均未命中本轮敏感标记。
- 浏览版再运行 narrow.py replay browse。按系统栏实测调整 wm size 为 840×1716，对应 WebView 320×582、16 号、150%。英文深色和中文浅色的用户码节点 clientWidth 与 scrollWidth 均为 145。两个场景均在“已登录 GitHub”成功提示出现后立即从我的重开账号并滚动到退出。英文在 1.37 秒、中文在 1.49 秒时，提示已移除，退出键上缘内 2 px、中心及下缘内 2 px 均命中。截图分别在 2.01 秒与 2.30 秒完成，早于 3.8 秒自动消失时限。系统 input tap 均完成退出，已还原尺寸。

## 09A 受控 APK 回放

样本来自 C:/Y09AR/samples，复制到 C:/Y10RD/samples，均为 org.yezi.fixture，版本码 25 和 26 的 SHA-256 分别为 ebbda63474a587dafd19a8890db06d2b978c0f986d3df9af5a56180a562eafb4、37f5d841a11b08f13b0869aadc15415e1039a8e7f4e2e1c31560b214e7d0a7c5。详情、发行资产与摘要来自本机回放服务，执行下载的版本由 code.txt 确定。

- API 24 原样包检查完成后，runglobal.ps1 先验证本轮专用空白 AVD、匿名状态和在机浏览版摘要，再只重置该机调试应用的本轮演示数据，恢复屏幕尺寸与系统字号。改装回放安装版。managed24/global24.py、missing.py 核验 #25，确认安装后提示未知来源需全局开启。进入系统安全设置返回未授权。再次进入只在此 AVD 切到 1，返回改为要求再次确认。复位 0 再确认，重新提示。临时删去开关，读值 null，确认后显示无法读取，无打开设置按钮。全程四次检查均无安装记录。开关已复位 0，再次确认无转发后关闭。
- API 36 在 Y10RB36 执行 runmanaged.ps1，对应 flow.py browse consent cancel reclaim switch upgrade remove。浏览回放包核验 #25，没有安装入口，受限命令被拒。覆盖为安装回放包，先拒绝、再允许本来源安装，回到应用只更新提示，必须再次确认。授权页往返前后直接读均 unavailable，两次返回都无提交。确认后在系统安装页取消，首条记录 cancelled。
- 重试时系统确认页仍在，只回收本轮调试进程。首次脚本仍对已退出的 WebView 做截图前检查，提示 WebView disconnected。改为核对无应用进程、系统安装窗口和第 2 条仍为 active=1、installed=0 后直接截系统页。用 flow.py after_stop switch upgrade remove 继续，未重做安装尝试。系统安装 #25 后由回执接收器拉起 PID 2983，私有记录仍未结算。覆盖为原样浏览版，连续两读均 disabled，受限命令拒绝，未决记录保持。两条回执合并 SHA-256 前后同为 7d545369f6421b204d22a5314fcd6963d5e8416a2b73837c3ad5d517e1402d86。原样安装版未声明自有样本，连续两读均 unknown。恢复可查样本的回放安装版，只有第 2 条切换为 active=0、installed=1。再次读取保持已安装。
- 从回放源发现更新并重新核验 #26，系统 UPDATE 后第 3 条记录成功。#25 和 #26 均在系统安装后复核在机样本摘要。实际打开自有应用，查看解除关联确认并取消，系统卸载选择取消后仍为 confirmed #26，再次卸载确认后 pm path 已空、管理状态 removed，历史安装成功记录仍在。

## 局限与清理

API 24 的一条中文告警在主机脚本重定向后乱码，脱敏日志略去该文本。界面可查 [安装版断网图](api24/install-offline.png)，程序状态 network 及重试编号另有记录。系统窗口命令经 head 提前关闭输出管道，个别调用提示 Broken pipe，脚本仍取到状态栏位置并完成系统触控。

无真实 GitHub 授权、公开项目写入、第三方网络下载、厂商浏览器或真实低内存回收。日志核验仅限当时可读样本。未在本轮回放 09A 全套文档授权、混合坏源场景，也未验证 API 25、ARM64 真机、Apple 目标或真实设备迁移。保留 [08 发布条件](../../../android-08-release/evidence/decision.md) 和旧 WebView 限制。三个 AVD 结束前均检查无转发，按名称限定关闭。API 36 两台均确认已匿名、原始屏幕尺寸，管理机已卸载自有样本。临时服务已停，临时叶证书私钥已删除。复跑使用新目录或先移除服务停止标记。

## 模拟器截图（本机留存）

| 设备和来源 | 画面 | 像素 | SHA-256 |
| --- | --- | --- | --- |
| API 24 原样 | [browse-custom](api24/browse-custom.png) | 1080×1920 | `db66b2cb6ac6a00e341628d3b9fb15ad3c0200547f3c2a234f261499dc21264c` |
| API 24 原样 | [browse-ime](api24/browse-ime.png) | 1080×1920 | `01ec1ec414b310545ce6eeb0e4f2dcc610d383ac6b80d0ad4ac94cfe5298d91e` |
| API 24 原样 | [browse-login](api24/browse-login.png) | 1080×1920 | `ae02aacf586af4ce39427c76b5e9a20e8e0e32506df15e7e46a197a7d2c7445b` |
| API 24 原样 | [browse-mine](api24/browse-mine.png) | 1080×1920 | `5ff9b5ddd4023f03308735acb7196b8755bdf3781670f649f0a1a771986524f6` |
| API 24 原样 | [browse-offline](api24/browse-offline.png) | 1080×1920 | `4f3d08a5c31e5593d33124f7dd0de710166f1c1487c5285ca9d30dac6d40536d` |
| API 24 原样 | [browse-project](api24/browse-project.png) | 1080×1920 | `9684f9538428d588389017711b0dea992fab727bcf1890a765e6355d5b6566f2` |
| API 24 原样 | [browse-purpose](api24/browse-purpose.png) | 1080×1920 | `cf9dc49b88dcadcbd3e1de5475aa989c9580fdc3ffd29ec1590ee6fa8c74cb75` |
| API 24 原样 | [browse-return](api24/browse-return.png) | 1080×1920 | `acd6020e0b4a780529a1deec6622765ad84a9542d1ab0fa3babf93e9937d021d` |
| API 24 原样 | [browse-settings](api24/browse-settings.png) | 1080×1920 | `561114b48a92b57e6ab2ab5a06c47b3e997a1a1ec80a037b1f0a1c659ccb79cc` |
| API 24 原样 | [install-custom](api24/install-custom.png) | 1080×1920 | `039e121eb5ceacaceb9f537166bbc60d1445dc97bcb5392e6c8b4c6e1b91772c` |
| API 24 原样 | [install-ime](api24/install-ime.png) | 1080×1920 | `f901bd28f9c181ff52d38ea7cd92083aec48b6315e5dd819a4452a36ed439660` |
| API 24 原样 | [install-login](api24/install-login.png) | 1080×1920 | `ffb44a20b737503ac7483589a8783f9e432f70603cbccfe3791dc53c8d8a28ae` |
| API 24 原样 | [install-mine](api24/install-mine.png) | 1080×1920 | `461790de2748f831724a2a14ffc0fda7784bbc7b8bb5ec5bc7153242d95a1ae8` |
| API 24 原样 | [install-offline](api24/install-offline.png) | 1080×1920 | `483307218c9d69e174dd55f3ce136272e1d3ce96001a679fc7c5ae77979e067d` |
| API 24 原样 | [install-project](api24/install-project.png) | 1080×1920 | `dea8c4e3d428fcf7e82e4d32cf4d59ce1cdcf6cedd3edd1c91eab840ccd12443` |
| API 24 原样 | [install-purpose](api24/install-purpose.png) | 1080×1920 | `ab3d53114efc5a5d685488e480d8ecd8a40237e2f2d421ce0555a9b4d05baa95` |
| API 24 原样 | [install-return](api24/install-return.png) | 1080×1920 | `83b20baf6cbe7c151f02bdf32181b8e68fce802a8a4ce419dc3b261c34ad863b` |
| API 24 原样 | [install-settings](api24/install-settings.png) | 1080×1920 | `05a30520657c016bbc8830491fa6658941493f16b861746c2c457009c5cea847` |
| API 24 回放 | [managed-24-denied](device/managed-24-denied.png) | 1080×1920 | `a84e238c9157c1b8d83175d37315dfe3a91757999856ab17c8e3c96ea7699eb2` |
| API 24 回放 | [managed-24-global](device/managed-24-global.png) | 1080×1920 | `0dc1e47ecadd792f5aede910b54f30f60277c8e2e2cce0c0a3156ace01c270d0` |
| API 24 回放 | [managed-24-granted](device/managed-24-granted.png) | 1080×1920 | `bd7b93544ab30047480afb4fdf239c2510851a838c5da4f98c989f0b207d97fb` |
| API 24 回放 | [managed-24-missing](device/managed-24-missing.png) | 1080×1920 | `069904d2515fe16e93d15a6011f9795a180c5b357f703060bfa9b301cb65a1eb` |
| API 24 回放 | [managed-24-revoked](device/managed-24-revoked.png) | 1080×1920 | `0dc1e47ecadd792f5aede910b54f30f60277c8e2e2cce0c0a3156ace01c270d0` |
| API 24 回放 | [managed-24-security](device/managed-24-security.png) | 1080×1920 | `ba61c63540e76d8d776b96a423269109243d0dbf411b6a61e0fda2a1d18740bd` |
| API 36 回放 | [managed-browse](device/managed-browse.png) | 1080×2400 | `5eb96cda94bef334b35853d7a2c4be9e977fe0b393c2b88c0490ad0cbb4fe6f1` |
| API 36 回放 | [managed-cancelled](device/managed-cancelled.png) | 1080×2400 | `718590ca1137835d290e3ceaa31ee0dcda66ebddb3bb871d300441bfd13aa45e` |
| API 36 回放 | [managed-confirm](device/managed-confirm.png) | 1080×2400 | `adf1658998af12c64816ebc79aa61112330b3b2ba7a0270ea5f366eed60b25e0` |
| API 36 回放 | [managed-denied](device/managed-denied.png) | 1080×2400 | `cc2e3ee2475650fa6240121474d3848db02240f890a1add45d331cccc2acf8de` |
| API 36 回放 | [managed-explain](device/managed-explain.png) | 1080×2400 | `ab678b8a02e265698e3d4fa56d8fb6e0516e82d7b61d7e9b73e380915eedae7d` |
| API 36 回放 | [managed-granted](device/managed-granted.png) | 1080×2400 | `288d99bf9c69b046ae4476bd893a1c1705c0ceb904e47f0b13fd7f723b9a3aa7` |
| API 36 回放 | [managed-launch](device/managed-launch.png) | 1080×2400 | `afd1cd257ee9fa5edabe849dd3c5acfde816883716f870e201d26d67c54247a4` |
| API 36 原样接回放数据 | [managed-receipt-browse](device/managed-receipt-browse.png) | 1080×2400 | `84ef216a35009b24aac823179aab0207e89d82cecc09bc978b9cae4ac2971c68` |
| API 36 回放 | [managed-receipt-done](device/managed-receipt-done.png) | 1080×2400 | `7059d41ab18a3914439973e20c8fed997957607265e2adb6177bb0a5863c2947` |
| API 36 原样接回放数据 | [managed-receipt-unknown](device/managed-receipt-unknown.png) | 1080×2400 | `e83f188026ace6b57812f9bed677162703a454344db7e4279baf66be352ca582` |
| API 36 回放 | [managed-reclaimed](device/managed-reclaimed.png) | 1080×2400 | `5d9876367f4ef13250fa79772e0d229c16542e0fca892568ab28e215b4fd099d` |
| API 36 回放 | [managed-remove-CANCEL](device/managed-remove-CANCEL.png) | 1080×2400 | `696bcc46607b5ff74739477a2fb73e499efb600c3a37797b533876ee984c7d70` |
| API 36 回放 | [managed-remove-OK](device/managed-remove-OK.png) | 1080×2400 | `b2b3b3d329281fbe74ec898d7d87cfcfef9d5dbb7e4e06e737eebb5c41bc2af8` |
| API 36 回放 | [managed-removed](device/managed-removed.png) | 1080×2400 | `fa0f79b9af98b6fb06bc92920f7732fe0b622e36a7586db61b422e99d1942680` |
| API 36 回放 | [managed-settings](device/managed-settings.png) | 1080×2400 | `ef8d0981eec3056040b675c44d07f71212ff260f7fa3eb5a023148791a9dcf53` |
| API 36 回放 | [managed-system](device/managed-system.png) | 1080×2400 | `9cae239fcf34200e56e19abec2862aade8a9ca726faf13f3e17176146318d07a` |
| API 36 回放 | [managed-unlink](device/managed-unlink.png) | 1080×2400 | `2a2b18af99193a59777dd66170e82d229bec83a72078b960198cc283685acd7c` |
| API 36 回放 | [managed-update-found](device/managed-update-found.png) | 1080×2400 | `84d0f3fd70507e1106230dfd6380335765880728bf2ff5b3ffa2111efa3863e6` |
| API 36 回放 | [managed-update-system](device/managed-update-system.png) | 1080×2400 | `f29fa4d9a8463329ccedc253506c6a6c3f933c20b9d14a52a884011d929082c1` |
| API 36 回放 | [managed-upgrade-confirm](device/managed-upgrade-confirm.png) | 1080×2400 | `16de838d5b8d93f09b2a9b9d369917af04741e843497cd742c3961cc641c4a54` |
| API 36 回放 | [managed-upgraded](device/managed-upgraded.png) | 1080×2400 | `c88e22687df8edfdb8836fd817e3606210e5c924dab47cab190dfda35660ea01` |
| API 36 回放 | [narrow-en-US-code](device/narrow-en-US-code.png) | 840×1716 | `bcbf37d27e9d16099f3e96ea5f4cf3c96d724c8e7f03ac5c85153abb3557aa1e` |
| API 36 回放 | [narrow-en-US-exit](device/narrow-en-US-exit.png) | 840×1716 | `a0fa5cab4bc105369241dde765531d91d31601d68248cf0ad4da7a7c65fb5e7c` |
| API 36 回放 | [narrow-en-US-mine](device/narrow-en-US-mine.png) | 840×1716 | `a3463499dc7f8aebccde17c6f44561b6576d4a0ad9ea6108ccc61534fb84673a` |
| API 36 回放 | [narrow-zh-CN-code](device/narrow-zh-CN-code.png) | 840×1716 | `1bab3ca3797566efb1331607dce54cc3fb191aafca56e4a56cd862e4ce8f11c0` |
| API 36 回放 | [narrow-zh-CN-exit](device/narrow-zh-CN-exit.png) | 840×1716 | `a6c16435cd47d8b59d203d1a241c9a49cef0a15b69c9b0191e842849ea8c1356` |
| API 36 回放 | [narrow-zh-CN-mine](device/narrow-zh-CN-mine.png) | 840×1716 | `53cfc183d05f1bf57a2d7ff3cc6d0018ffa63e8c77638d31179193d5a456de0f` |
| API 36 原样 | [platform-browse-landscape](device/platform-browse-landscape.png) | 2400×1080 | `20f77901c59b36b38d027bf5710e4bf0b91b0696ec86791e356327bc20ac09f7` |
| API 36 原样 | [platform-browse-overlay](device/platform-browse-overlay.png) | 1080×2400 | `9ae6b68d8afc71c38088f777fd1859a76c677d19ca0891390871a6687ebd9eb7` |
| API 36 原样 | [platform-browse-prefix](device/platform-browse-prefix.png) | 1080×2400 | `fab4cb1dd552a06d773e8b2bb0c7a0e71bd05529199a271a91acebe90b9af8c4` |
| API 36 原样 | [platform-browse-restore](device/platform-browse-restore.png) | 1080×2400 | `fab4cb1dd552a06d773e8b2bb0c7a0e71bd05529199a271a91acebe90b9af8c4` |
| API 36 原样 | [platform-browse-return-home](device/platform-browse-return-home.png) | 1080×2400 | `12921e3e80715aa5d5c55f607003acbc7850e6feeb2bcdd57f153dc59faf004a` |
| API 36 原样 | [platform-browse-settings](device/platform-browse-settings.png) | 1080×2400 | `c45e25bfcaef592a968021fea5e34917a398b9320f7f49845d5817f78b122f69` |
| API 36 原样 | [platform-browse-unavailable](device/platform-browse-unavailable.png) | 1080×2400 | `39cb048ff54c45c9e63bea98ec0052e9fe467d8379929ef1279c3097db634c4d` |
| API 36 原样 | [platform-install-landscape](device/platform-install-landscape.png) | 2400×1080 | `68f1e7d5f4db76cc7a35e1d05805e63e73a2cdccd6be02c5bf1c451daf75b22a` |
| API 36 原样 | [platform-install-overlay](device/platform-install-overlay.png) | 1080×2400 | `df8ed5513bd84ef19a99a323061c56641eb94fa5a67e8e758e0c2144945d6e56` |
| API 36 原样 | [platform-install-prefix](device/platform-install-prefix.png) | 1080×2400 | `cc26d19147479174f799060f74c773e1fff6ba219aa3b8777ca44d2b28b62417` |
| API 36 原样 | [platform-install-restore](device/platform-install-restore.png) | 1080×2400 | `cc26d19147479174f799060f74c773e1fff6ba219aa3b8777ca44d2b28b62417` |
| API 36 原样 | [platform-install-return-home](device/platform-install-return-home.png) | 1080×2400 | `fb6d8d1cf42dbcd07c16e747b8206458c4a261dd335f6e3704eb1a9fbad89079` |
| API 36 原样 | [platform-install-settings](device/platform-install-settings.png) | 1080×2400 | `735b95e403b5c80efb48b34107d703b3eb894cc2696c9ce7472f30f82bb19d72` |
| API 36 原样 | [platform-install-unavailable](device/platform-install-unavailable.png) | 1080×2400 | `c2dadd10b18600bb99781dfa4f42ff1266f82de0350e9c257fe5d0cbf065b783` |
| API 36 原样 | [product-browse-anonymous](device/product-browse-anonymous.png) | 1080×2400 | `c67d435a59d21f592f70115250f3c67f5d3e42bb68785f8762ea50da8d37bccd` |
| API 36 原样 | [product-browse-ime](device/product-browse-ime.png) | 1080×2400 | `43689450dad8bc5e2a70a4c33890ad8a0d698a47d3649bd5466ff55b2f4828c0` |
| API 36 原样 | [product-browse-mine](device/product-browse-mine.png) | 1080×2400 | `4c68f0c2ac7a7aff5d6be4d4c585cd6bbe3d5475842964109c1b5c41868e135c` |
| API 36 原样 | [product-browse-offline](device/product-browse-offline.png) | 1080×2400 | `f2918376618e26ac0ccd8ae1268182e1b554775acc5528ff5e91dee93c49f053` |
| API 36 原样 | [product-browse-project](device/product-browse-project.png) | 1080×2400 | `7e7fb3fc46d71487cc1da6040967b8d8bca257e4d8f87a28a922972d6be3ee39` |
| API 36 原样 | [product-browse-settings](device/product-browse-settings.png) | 1080×2400 | `b72c5d8128dc682ec92477674af6cda5e0756544c893013eed0c546e0878f41e` |
| API 36 原样 | [product-install-anonymous](device/product-install-anonymous.png) | 1080×2400 | `a30fa17d9aa79e12b04a7abb3b6271c9e36b352ebb79d3e3e0ac0c8be099cd1a` |
| API 36 原样 | [product-install-ime](device/product-install-ime.png) | 1080×2400 | `6d264197adfe4655b312913867abf078f976e52ef0710bb3be88112daa9bd8a6` |
| API 36 原样 | [product-install-mine](device/product-install-mine.png) | 1080×2400 | `3a8b4269e210f9dae838272428db772d6909ac76a5cc7a11600226a5f11ecc6d` |
| API 36 原样 | [product-install-offline](device/product-install-offline.png) | 1080×2400 | `10cd81348db833f1da94b311a1881b39df88bc886dd176ce7de160793a11410b` |
| API 36 原样 | [product-install-project](device/product-install-project.png) | 1080×2400 | `930ebc3e192fc392b50291961842e166da5a02c0ba3b9bc0bca94dcc574dc582` |
| API 36 原样 | [product-install-settings](device/product-install-settings.png) | 1080×2400 | `b5a2f152bfa982b5c27b393bba5cedbd8f893a888a1ab6361c00ff3a1f5ab66f` |
| API 36 回放 | [replay-browse-401](device/replay-browse-401.png) | 1080×2400 | `649e8a4732b655cdfdd7107e5f8a7933433180d12005913243750ba924c05269` |
| API 36 回放 | [replay-browse-browser](device/replay-browse-browser.png) | 1080×2400 | `c3f88a27a7f0c33b208af26aaf80cbf95fdcc03de0c043952bb5aba2699f24fa` |
| API 36 回放 | [replay-browse-code](device/replay-browse-code.png) | 1080×2400 | `6df7c5ff1360a9bce34a3600d7a7b8956c716a48c205ede9b511ba5135242d1f` |
| API 36 回放 | [replay-browse-denied](device/replay-browse-denied.png) | 1080×2400 | `9df01fb02d2a8c98bd2aee9d72c9f60b99e60d7c73d4a4327219b5332fec0175` |
| API 36 回放 | [replay-browse-exit-b](device/replay-browse-exit-b.png) | 1080×2400 | `a6cd40e69d58c21c4eb51b9800f72769e7acca1d15041e6bf292f382747b8092` |
| API 36 回放 | [replay-browse-expired](device/replay-browse-expired.png) | 1080×2400 | `a0711fa45ce7db2963ccd6ecdad57374dbc956723001c7bbfdf266502a5935e9` |
| API 36 回放 | [replay-browse-interrupted](device/replay-browse-interrupted.png) | 1080×2400 | `ae7f14141fd23f4161310144d0813e371687330108457d1fd291a873a4080ab8` |
| API 36 回放 | [replay-browse-invalid](device/replay-browse-invalid.png) | 1080×2400 | `c5629b4e5d6af86a5859e919d79d5822ed2c2458845d06364154256126f6ca18` |
| API 36 回放 | [replay-browse-long-b](device/replay-browse-long-b.png) | 1080×2400 | `a6cd40e69d58c21c4eb51b9800f72769e7acca1d15041e6bf292f382747b8092` |
| API 36 回放 | [replay-browse-manual](device/replay-browse-manual.png) | 1080×2400 | `3144ef6d48fba49d1dca93d34077f0846f05c9609ef4179efae04c5136fbeade` |
| API 36 回放 | [replay-browse-mine-a](device/replay-browse-mine-a.png) | 1080×2400 | `8e008ea9fb454dfdcdc738171c90416d24f716b879fbcc184142e94ca4591829` |
| API 36 回放 | [replay-browse-network](device/replay-browse-network.png) | 1080×2400 | `bfa0eedd2ea4c4aef629bcfa2e90de9a3aa973378943ca4c4a3da738e061a12c` |
| API 36 回放 | [replay-browse-no-org](device/replay-browse-no-org.png) | 1080×2400 | `75b0d2ecd9fb4d5aa7ef528f3aec1be3ca4c47ba5ed5c5ce35b98597166f9098` |
| API 36 回放 | [replay-browse-no-user](device/replay-browse-no-user.png) | 1080×2400 | `67bf424dcac1a8465dbe40301a45ab2d7a7f0fda85238f5389c884fad0d8db4a` |
| API 36 回放 | [replay-browse-offline](device/replay-browse-offline.png) | 1080×2400 | `037c8431bbf031c38d318ed3e3f87f1480bbb4dfc00a5d599d9d5b7199b0cc57` |
| API 36 回放 | [replay-browse-project](device/replay-browse-project.png) | 1080×2400 | `d3dd0c5441fc561b4139170436db772e284fbee82365b9c8960d4a70a9278d1b` |
| API 36 回放 | [replay-browse-reject-b](device/replay-browse-reject-b.png) | 1080×2400 | `4a2f5d1ef21bb682dc5a47ccda922b8b40db967f96e4c0a64de44a7a0a8c4db8` |
| API 36 回放 | [replay-browse-restored](device/replay-browse-restored.png) | 1080×2400 | `8e008ea9fb454dfdcdc738171c90416d24f716b879fbcc184142e94ca4591829` |
| API 36 回放 | [replay-browse-returned](device/replay-browse-returned.png) | 1080×2400 | `bfd368ea77e810a35a2ba584a0180412352c5e6cd8ee44f964de6d8332b3957b` |
| API 36 回放 | [replay-browse-settings-a](device/replay-browse-settings-a.png) | 1080×2400 | `e4d31d26afa59265445345fe2d250e6476642fc184fea19df2a18ac0b40e0d25` |
| API 36 回放 | [replay-browse-settings-b](device/replay-browse-settings-b.png) | 1080×2400 | `9229a478bb0750b11a777c629af1c240b0e609fb196b1258907fc0639b77eb00` |
| API 36 回放 | [replay-browse-signed-out](device/replay-browse-signed-out.png) | 1080×2400 | `727901cb74a55a1c6b9f21f2bd0d6ed49f408caf05c8d6020bd777acc0ed05c9` |
| API 36 回放 | [replay-browse-storage](device/replay-browse-storage.png) | 1080×2400 | `7de2856e8c00ce4cbde1bbd2671725bd1fe484590a7ec52aa59611a0ec5f706f` |
| API 36 回放 | [replay-browse-unavailable](device/replay-browse-unavailable.png) | 1080×2400 | `c9011bfff24bc15b21adc9f142908a1b0ccc81b3357966b22d866bf77b96eff5` |
| API 36 回放 | [replay-install-401](device/replay-install-401.png) | 1080×2400 | `434adc756fef7884bf0722a7adf0efd2c6d5a07b0cdaa368fea1898423015138` |
| API 36 回放 | [replay-install-browser](device/replay-install-browser.png) | 1080×2400 | `9a4d4d8a7d1dc8ab50a158e74a0626d99eda4991da66b0c2b4d6e5dec7c2e08a` |
| API 36 回放 | [replay-install-code](device/replay-install-code.png) | 1080×2400 | `3e8c1e656ae1a0b91d93cfde3d0f6201cc5715cf3f36142d71c6413098841fd0` |
| API 36 回放 | [replay-install-denied](device/replay-install-denied.png) | 1080×2400 | `0b94c264028756ccc81476612eaef7c626f408603c996ea6f366844e1c46db2f` |
| API 36 回放 | [replay-install-exit-b](device/replay-install-exit-b.png) | 1080×2400 | `dc01287d017c7342e4b99eb5847f1e359e841c9fee9755fa43337a1f528c7674` |
| API 36 回放 | [replay-install-expired](device/replay-install-expired.png) | 1080×2400 | `b5724c51b0ffe46ee0f1d0a12ccd15af22ce93335890de9122293ac792e433b3` |
| API 36 回放 | [replay-install-interrupted](device/replay-install-interrupted.png) | 1080×2400 | `89ca8ba79133fd4f745159059b45af2f39cd2045178a7f887372b632f0e178cb` |
| API 36 回放 | [replay-install-invalid](device/replay-install-invalid.png) | 1080×2400 | `fd5536f66736bd061c2e9e043b1b6ee7eab516a03953918d90e8c25710ee7230` |
| API 36 回放 | [replay-install-long-b](device/replay-install-long-b.png) | 1080×2400 | `dc01287d017c7342e4b99eb5847f1e359e841c9fee9755fa43337a1f528c7674` |
| API 36 回放 | [replay-install-manual](device/replay-install-manual.png) | 1080×2400 | `816319c5c9748686ee92c930f6ba5f94f038fa460a7faf56d343dc7877fe9984` |
| API 36 回放 | [replay-install-mine-a](device/replay-install-mine-a.png) | 1080×2400 | `bbed8e58d38e9c17692f141354448454220620a7643c2e2851f2b176d13532e6` |
| API 36 回放 | [replay-install-network](device/replay-install-network.png) | 1080×2400 | `4270ea6056469918553853b106fa14646a229cc6a6dec62cf71340e76a993067` |
| API 36 回放 | [replay-install-no-org](device/replay-install-no-org.png) | 1080×2400 | `3152e781bc9f4f5fcd6c4969a5377a1c59160e8c02cc03139b397472c60f6ca0` |
| API 36 回放 | [replay-install-no-user](device/replay-install-no-user.png) | 1080×2400 | `399f8b44db6b75b32d2b18c0ef5f406bcfb1851d0ba31b71e8bc3cc41b0322f3` |
| API 36 回放 | [replay-install-offline](device/replay-install-offline.png) | 1080×2400 | `f2c746f969df16e4e09501b97f0aad2a070c0c832570bba4fe83af035af5db06` |
| API 36 回放 | [replay-install-project](device/replay-install-project.png) | 1080×2400 | `147b131e5729165553fb44b3a0a70549f3de2c7bdccb14566be6ef05c15702c9` |
| API 36 回放 | [replay-install-reject-b](device/replay-install-reject-b.png) | 1080×2400 | `944aa466f27b5da467978ec4de46fd61617110bd169f12074fbb2fed74ab954d` |
| API 36 回放 | [replay-install-restored](device/replay-install-restored.png) | 1080×2400 | `3038c885a7a52b4c82b266847469f882218f8cb6b32b52c768a1c5f81375b140` |
| API 36 回放 | [replay-install-returned](device/replay-install-returned.png) | 1080×2400 | `ca2c1a26e5970d3cfc91d409db2fca9d82a19b1cf5a8bace4f4c99dbda586477` |
| API 36 回放 | [replay-install-settings-a](device/replay-install-settings-a.png) | 1080×2400 | `4b2b81b79a5b368932c982b28536e5d7e69ea113f759b222f120711cee9f0179` |
| API 36 回放 | [replay-install-settings-b](device/replay-install-settings-b.png) | 1080×2400 | `3de95587d758c4b9194f648d45ef52915ea043809b33dc40010e0935d769d2d0` |
| API 36 回放 | [replay-install-signed-out](device/replay-install-signed-out.png) | 1080×2400 | `242cbeb9f4c47ed87dab1c65dbdf6409e63ef28cfc6f603c803750010839ba58` |
| API 36 回放 | [replay-install-storage](device/replay-install-storage.png) | 1080×2400 | `353bd056a8bf5661ad6587e976abfb91189a8042c238a49e37eabc64c608e355` |
| API 36 回放 | [replay-install-unavailable](device/replay-install-unavailable.png) | 1080×2400 | `85ee925544bbf8da3ffd63d8c4ed79a6117e6707b7fe0323fc9149e0710f7205` |
