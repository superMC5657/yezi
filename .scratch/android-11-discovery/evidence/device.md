# 设备记录

2027-01-01。Windows x64，Emulator 36.4.9.0，专用空白 AVD Y11A36，AOSP API 36 x86_64，1080 × 2400，420 dpi，只监听 emulator-5594。设备上原先没有叶子的包。两个包来自 `715ced90`，包名 `com.yezi.mobile.debug`，0.4.3 #4003，含 arm64-v8a 与 x86_64，v2 签名通过。

| APK | 字节 | SHA-256 |
| --- | ---: | --- |
| product-install.apk | 286072508 | `7840d430c255ef01b8f0c71bfde765c3b041afdd038d8aced2e0cefee957788f` |
| product-browse.apk | 286072508 | `46ec4894e850151b11c994b3562fde582976ee5055db1720a9a6e36bc8fe3dc5` |

`check_apk.py` 对两包均通过，新增命令全部在授权列表内。浏览版没有安装权限、目标包名和安装组件。安装后读取设备上的 base.apk，摘要与上表一致。

联网部分经主机代理访问真实的 GitHub 和 doforce，只有匿名读取，没有登录，没有写操作。界面操作由系统触控和返回键完成，状态从 WebView 调试接口读取，公共部分见 [d.py](device/d.py)。

## 结果

| 步骤 | 渠道与网络 | 观测 | 记录 |
| --- | --- | --- | --- |
| 全新安装后冷启 | 安装版，飞行模式，无默认网络 | 默认 Android 53 项，全部 433 项，五个平台和其他各有数量。空选择有提示。网络应用 6 项。7 天和最近更新为空，给出下一步。趋势提示当前离线 | [输出](device/install-offline.txt) · [脚本](device/offline.py) |
| 跨端路径 | 安装版，联网 | 清空平台、重置、改为全部平台并按星标排序，加载两页共 40 项。搜索 yt-dlp，本地 2 项，在线两页 39 项，无重复。打开未收录项目再返回，仍为 39 项，滚动位置均为 899.8。关闭搜索、切到趋势和最新、回到分类，筛选、排序和 40 项均在 | [输出](device/install-online.txt) · [脚本](device/online.py) |
| 软键盘 | 同上 | 输入法弹出，网页高度由 818 变为 523，结果和底部导航可见 | [截图](device/install/search-empty.png) |
| 六榜 | 安装版，联网 | 周 14、日 15、月 25、新秀 20、上升 15、健康 15 项。新秀没有周期增量，只显示总星标。匿名配额用尽后，单个仓库标为信息加载失败，榜单和重试保留 | [输出](device/install-boards.txt) · [脚本](device/boards.py) |
| 语言 | 安装版，联网 | Rust 的周榜和上升榜返回不同的项目 | [输出](device/install-languages.txt) |
| 断网重开 | 浏览版 | 安装能力为 unsupported，查询和卸载为否。上次榜单、搜索历史和 19 项在线结果可读。刷新失败后 15 项仍在，提示离线和榜单时间。详情没有安装和关联操作 | [输出](device/browse-offline.txt) · [脚本](device/reopen.py) |
| 断网重开与清空 | 安装版 | 与浏览版相同。清空历史、结束进程后再开，历史为空 | [输出](device/install-reopen.txt) |
| 过期搜索结果 | 安装版，飞行模式 | 取得 5 分钟后再搜，显示缓存时间和 19 项 | [输出](device/install-stale-search.txt) · [截图](device/install/stale-online.png) |
| 最窄与最大字号 | 两渠道，英文深色，840 × 1745 物理像素，字号 16，缩放 150% | 网页 320 × 582，无水平溢出，三个标签不重叠，榜单弹窗可滚动 | [目录](device/browse/browse-narrow-catalog.png) · [趋势](device/browse/browse-narrow-trends.png) · [榜单](device/browse/browse-narrow-boards.png) |

全部 30 张 PNG 留在本地。其余画面见 [install](device/install/) 与 [browse](device/browse/)。

## 过程中的问题

- 前一版安装包在离线时加载趋势失败，恢复联网后再进趋势页仍是旧的失败提示。`715ced90` 修复，最终包重跑同一顺序后自动加载出榜单。
- 首个安装包的匿名配额尚未用尽，当时已取得富卡的项目显示了图标和平台，例如月榜的 Decepticon 为 Windows、macOS、Linux。最终包复跑时配额已用完，这部分没有重复观测，由宿主与前端测试覆盖。
- 一次首启脚本在会话就绪前调用写命令，得到 `session_stopped`。应用界面会等会话就绪，脚本改为先等首页出现。

## 未执行

没有 ARM64 真机、API 24 设备和 iOS 设备。限流和超时的整榜失败没有在设备上制造，由固定响应验证。没有使用 GitHub 账号。
