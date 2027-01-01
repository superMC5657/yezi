# Android 10 账号 · API 24 原样调试包

2027-01-01，Windows x64，`dev-android`，被测产品 `71981d428731571088cce4ba35f23a8e38b11caf`。两版启动、匿名账号入口、Client ID 输入、断网重试和系统返回均通过。下面是 AOSP 模拟器上的实测，未使用固定响应回放。18 张 PNG 保留在本地 `api24/`。

| 包与界面 | 本机路径及 SHA-256 | 设备观测 |
| --- | --- | --- |
| 安装版，简体中文、浅色 | `C:/Y10/product-install.apk` · `c22c048440fbca373e67ddb7cb1826df1a62e180cf9b0828a281fbea4e144c4b` | PID 3158，install 为 global，query、uninstall 为 true |
| 浏览版，英语、深色 | `C:/Y10/product-browse.apk` · `a3775fb0b4f263252f1a9cfb15901125112f06cdc2ebcbd995f487b5df7b722a` | PID 3873，install 为 unsupported，query、uninstall 为 false |

## 设备与复验条件

- 按 [08 的 WebView 方法](../../android-08-release/evidence/api24.md)和 [09A 的隔离方式](../../android-09a-platform/evidence/review/README.md)准备 `C:/Y10bridge`。复制 SDK 的 emulator、platform-tools、system-images/android-24 及 WebView 更新包。单独的 ANDROID_USER_HOME 和 ANDROID_AVD_HOME，空白 AVD `Y10Bridge24` 仅沿用 Pixel 的 config.ini。Emulator 36.4.9.0、WHPX、adb 37.0.0，AOSP Android 7.0 x86_64 revision 8。启动参数为 `-avd Y10Bridge24 -port 5596 -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 2048 -dns-server 127.0.0.1`。
- 以下 adb 操作统一限定 `-s emulator-5596` 并先用 `emu avd name` 确认名称。首次探测时服务尚未就绪，等待 `sys.boot_completed=1` 后重查。系统账号 0，初始无 com.yezi 包。禁用移动数据、从快捷面板切至飞行模式并关闭 Wi-Fi。网络前后均检查 `airplane_mode_on=1`、`Active default network: none`、IPv4 路由和 IPv6 默认路由为空。关闭本机未知来源开关。
- 初始系统 WebView 52.0.2743.100，先用 `install -r C:/Y10bridge/webview.apk` 更新，SHA-256 为 `409a16424ec3cf8889bdd0f422b372a4d35a3b55cb46e2e323137c9fba6195e0`。两次启动的 WebView 均报告 Chrome 113.0.5672.136。未在 52 启动本轮产品，仍保留 09A 的旧 WebView 限制。
- 物理 1080×1920、420 dpi，`shell wm size 840x1491`、`shell settings put system font_scale 1.4`，应用字号 14、缩放 100%。先后用 `install -r` 安装两个包，对 `pm path com.yezi.mobile.debug` 指向的 base.apk 经 `exec-out cat` 取摘要，逐一与上表相符。两次启动都先读取 `get_startup_snapshot`，均有设备信息与 APK 下载能力。经 `save_appearance` 写入当次语言和主题并重载 WebView。浏览版首次启动继承安装版浅色中文偏好，重载后为深色英语。
- 复跑在独立空白设备上按同样顺序操作。本地脚本为 `C:/Y10bridge/avd.ps1`、`avd24.py` 和 `journey.py`，后两个脚本依次以 install、browse 为参数，日志为 `start-<渠道>.log` 和 `journey-<渠道>.log`。调试 WebView 读取坐标、快照和滚动值，必要时将控件滚至可见区域。触控、输入、返回和截图分别用系统 `input tap`、`input text`、`input keyevent BACK`、`exec-out screencap -p`。每次访问 WebView 后移除该次临时转发。结束时该 AVD 无正反向转发，核对名称后用 `emu kill` 关闭，序列号已离线。

## 操作与截图

| 实测步骤 | 安装版 | 浏览版 |
| --- | --- | --- |
| 首页进入我的，账号显示未登录。点击头像行，授权用途与继续匿名浏览说明可见 | [我的](api24/install-mine.png) · [账号](api24/install-login.png) | [Me](api24/browse-mine.png) · [Account](api24/browse-login.png) |
| 展开 Client ID，输入虚构的公开标识 Demo24。键盘打开时焦点仍在输入框。按系统返回只收键盘。安装版再删除六个字符恢复默认，浏览版保留输入 | [键盘](api24/install-ime.png) · [留空](api24/install-custom.png) | [键盘](api24/browse-ime.png) · [自定义](api24/browse-custom.png) |
| 请求用户码时无默认网络。提示连接失败，保留重新获取入口。重试再次失败，按系统返回仍在我的 | [离线](api24/install-offline.png) | [离线](api24/browse-offline.png) |
| 从设置账号行再打开对话框，返回一次仍在设置，再返回我的和首页 | [设置](api24/install-settings.png) | [Settings](api24/browse-settings.png) |
| 从首页主推进入详情，点 GitHub 登录，核对项目授权用途，系统返回到同一项目同一滚动位置 | [frp](api24/install-project.png) · [用途](api24/install-purpose.png) · [返回](api24/install-return.png) | [Czkawka](api24/browse-project.png) · [用途](api24/browse-purpose.png) · [返回](api24/browse-return.png) |

两个包均观察到 `mobile_account` 的 flow 从 idle 到 network，重试时 attempt 由 1 到 2，返回后为 idle。授权代次保持 1，用户和用户码均为空。第一轮失败后对该次尝试直接调用 `account_action` 的 copy、open 均返回 false。系统返回前后详情容器 scrollTop 分别保持 89.524 和 60.190 CSS px，各自应用进程保持不变。

18 处取样的文档和可见账号控件均无横向溢出。视口为 320×496 CSS px，打开键盘缩至 320×250。对话框正文可纵向滚动，键盘上方可见完整输入值。截图保留系统输出的 1080×1920 原尺寸。

本机没有真实账号或登录凭据。未在 API 24 运行联网授权、成功复制、外部浏览器交互、账号切换或 401 场景。此结果仅覆盖表中组合，不能推断最低可用 WebView 版本或 ARM64 真机表现。
