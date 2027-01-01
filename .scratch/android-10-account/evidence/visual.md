# Android 10 · 移动界面固定响应回放

2027-01-01。前端源码 `71981d42`，Chromium 141.0.7390.37，触控视口。使用 [account_render.py](../../../apps/mobile/tests/account_render.py) 以本地 WebView 接口替身提供同一 `fixture/both` 项目。四列对应模拟的 Android 设备与渠道，每列 13 张。浏览器只加载生成的前端文件，其他地址一律拒绝。52 张 PNG 留在本地，路径相对本文件。

| 视口与显示 | 中文浅色安装版 | 英文深色浏览版 | 中文深色浏览版 | 英文浅色安装版 |
| --- | --- | --- | --- | --- |
| 宽 × 高，缩放，字号 | 390 × 844，100%，14 | 390 × 844，100%，14 | 320 × 568，150%，16 | 320 × 568，150%，16 |
| 我的 · 匿名入口与本地收藏 | [me](visual/zh-light-me.png) | [me](visual/en-dark-me.png) | [me](visual/zh-dark-me.png) | [me](visual/en-light-me.png) |
| 详情 · 授权用途与匿名可用项 | [project](visual/zh-light-project.png) | [project](visual/en-dark-project.png) | [project](visual/zh-dark-project.png) | [project](visual/en-light-project.png) |
| 展开自定义 Client ID 并输入公开样本 | [client](visual/zh-light-client.png) | [client](visual/en-dark-client.png) | [client](visual/zh-dark-client.png) | [client](visual/en-light-client.png) |
| 等待 · 用户码占位与复制、打开分离 | [waiting](visual/zh-light-waiting.png) | [waiting](visual/en-dark-waiting.png) | [waiting](visual/zh-dark-waiting.png) | [waiting](visual/en-light-waiting.png) |
| 拒绝打开 · 手动地址，窄屏滚动至地址 | [browser](visual/zh-light-browser.png) | [browser](visual/en-dark-browser.png) | [browser](visual/zh-dark-browser.png) | [browser](visual/en-light-browser.png) |
| 用户码过期 · 重新获取 | [expired](visual/zh-light-expired.png) | [expired](visual/en-dark-expired.png) | [expired](visual/zh-dark-expired.png) | [expired](visual/en-light-expired.png) |
| 取消 · 返回同一项目详情 | [return](visual/zh-light-return.png) | [return](visual/en-dark-return.png) | [return](visual/zh-dark-return.png) | [return](visual/en-light-return.png) |
| 设置 · 长用户名、头像与缺少的授权 | [settings](visual/zh-light-settings.png) | [settings](visual/en-dark-settings.png) | [settings](visual/zh-dark-settings.png) | [settings](visual/en-light-settings.png) |
| 展开账号 · 完整用户名与 user、read:org | [scope](visual/zh-light-scope.png) | [scope](visual/en-dark-scope.png) | [scope](visual/zh-dark-scope.png) | [scope](visual/en-light-scope.png) |
| 滚至重新授权和退出入口 | [signout](visual/zh-light-signout.png) | [signout](visual/en-dark-signout.png) | [signout](visual/zh-dark-signout.png) | [signout](visual/en-light-signout.png) |
| 离线 · 保留账号，暂时无法验证 | [offline](visual/zh-light-offline.png) | [offline](visual/en-dark-offline.png) | [offline](visual/zh-dark-offline.png) | [offline](visual/en-light-offline.png) |
| 读取失败 · 与未登录区分 | [storage](visual/zh-light-storage.png) | [storage](visual/en-dark-storage.png) | [storage](visual/zh-dark-storage.png) | [storage](visual/en-light-storage.png) |
| 广场替身 · 说明用途和二次确认 | [comment](visual/zh-light-comment.png) | [comment](visual/en-dark-comment.png) | [comment](visual/zh-dark-comment.png) | [comment](visual/en-light-comment.png) |

## 复现

在仓库根运行，输出选择空目录。本次前端产物位于 `C:/Y10ui/latest`。

~~~powershell
pnpm --dir apps/mobile exec vite build --outDir C:/Y10ui/latest
python -B apps/mobile/tests/account_render.py C:/Y10ui/latest .scratch/android-10-account/evidence/visual
pnpm --dir apps/mobile exec vitest run tests/account.test.tsx
~~~

从我的本地收藏进入项目，打开账号，展开并填写自定义 Client ID，获取用户码。拒绝打开后仍能看到手动地址，模拟过期后等待区被替换。取消回到同一详情。再从我的进入设置，注入长用户名与缺少两项授权的账号，滚动检查退出入口，注入离线、读取失败。最后以模拟广场目的打开同一弹窗。仅使用全 X 占位串与叶子品牌图标，不含可用用户码、设备凭据或私人内容。

四组均通过水平溢出、控件最小 44 屏幕像素和未处理页面异常检查。窄屏用户名在入口最多两行，展开后显示完整名称。用户码完整可读，地址可分行，长内容在弹窗内滚动。此回放只模拟外观、账号快照和系统回执。软键盘与原生浏览器交互另按设备记录核对。广场、关注、画像与 Star 的身份检查、取消和迟到回调用 [Vitest 消费者替身](../../../apps/mobile/tests/account.test.tsx) 验证，未接入实际写操作。

## 已有页面回归

同一 Chromium 与移动前端，另跑 [原界面脚本](../../../apps/mobile/tests/render.py) 的基础和设置场景。两次退出码均为 0。附加 30 张移动图与 4 张离线桌面演示参照。演示沿用 09A 复验留存目录，桌面实测另见测试记录。

~~~powershell
$env:MOBILE_OUT_DIR="C:/Y10ui/latest"
python -B apps/mobile/tests/render.py C:/Y09AR/demo C:/Y10ui/legacy/base
python -B apps/mobile/tests/render.py C:/Y09AR/demo C:/Y10ui/legacy/settings --settings
~~~

- base · [mobile-dark](visual/legacy/base/mobile-dark.png) · [mobile-detail](visual/legacy/base/mobile-detail.png) · [mobile-failure](visual/legacy/base/mobile-failure.png) · [mobile-filters](visual/legacy/base/mobile-filters.png) · [mobile-landscape](visual/legacy/base/mobile-landscape.png) · [mobile-large](visual/legacy/base/mobile-large.png) · [mobile-light](visual/legacy/base/mobile-light.png) · [mobile-mine](visual/legacy/base/mobile-mine.png) · [mobile-offline](visual/legacy/base/mobile-offline.png) · [mobile-overlay](visual/legacy/base/mobile-overlay.png) · [mobile-restored](visual/legacy/base/mobile-restored.png) · [mobile-search](visual/legacy/base/mobile-search.png) · [mobile-unknown](visual/legacy/base/mobile-unknown.png) · [tauri-dark](visual/legacy/base/tauri-dark.png) · [tauri-light](visual/legacy/base/tauri-light.png)
- settings · [mobile-discover-en](visual/legacy/settings/mobile-discover-en.png) · [mobile-mine-en](visual/legacy/settings/mobile-mine-en.png) · [mobile-narrow-network](visual/legacy/settings/mobile-narrow-network.png) · [mobile-narrow-zh](visual/legacy/settings/mobile-narrow-zh.png) · [mobile-narrow](visual/legacy/settings/mobile-narrow.png) · [mobile-network-en](visual/legacy/settings/mobile-network-en.png) · [mobile-network-restored](visual/legacy/settings/mobile-network-restored.png) · [mobile-proxy-failure](visual/legacy/settings/mobile-proxy-failure.png) · [mobile-quotas-dark](visual/legacy/settings/mobile-quotas-dark.png) · [mobile-settings-light](visual/legacy/settings/mobile-settings-light.png) · [mobile-settings-ready](visual/legacy/settings/mobile-settings-ready.png) · [mobile-settings-tablet](visual/legacy/settings/mobile-settings-tablet.png) · [mobile-source-revoked](visual/legacy/settings/mobile-source-revoked.png) · [mobile-sources-confirm](visual/legacy/settings/mobile-sources-confirm.png) · [mobile-theme](visual/legacy/settings/mobile-theme.png) · [mobile-wide-dialog](visual/legacy/settings/mobile-wide-dialog.png) · [mobile-wide](visual/legacy/settings/mobile-wide.png) · [tauri-dark](visual/legacy/settings/tauri-dark.png) · [tauri-light](visual/legacy/settings/tauri-light.png)
