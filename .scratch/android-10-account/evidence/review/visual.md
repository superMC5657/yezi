# 移动视觉复验

产品 `23c6bc98`，Chromium 141.0.7390.37，触控视口，拦截外部请求。使用固定 IPC，浏览器图不证明设备授权、键盘或安装。PNG 只在本地工作树保存。[摘要](sha256.txt) 路径相对本目录。

## 账号与返回

[account_render.py](../../../../apps/mobile/tests/account_render.py) 使用同一 fixture/both。每列 14 张，共 56 张。逐场景检查可见控件尺寸、水平溢出、未预期命令和页面异常。登录成功后先确认提示出现，立即重开账号卡，将退出键滚入视口，断言提示已移除，按钮水平中心线上距上边和下边各 2 像素及中心均命中。长英文名称与缺少的权限在窄屏分行，滚动后可看到退出与取消。观察到中文窄屏用户码保持单行，打开被拒时可滚动至手工地址。软键盘实测另见设备记录。

| 操作与结果 | 中文浅色安装 | 英文深色浏览 | 中文深色浏览 | 英文浅色安装 |
| --- | --- | --- | --- | --- |
| 视口、缩放、字号 | 390×844，100%，14 | 390×844，100%，14 | 320×568，150%，16 | 320×568，150%，16 |
| 匿名入口与收藏 | [me](visual/account/zh-light-me.png) | [me](visual/account/en-dark-me.png) | [me](visual/account/zh-dark-me.png) | [me](visual/account/en-light-me.png) |
| 项目登录目的 | [project](visual/account/zh-light-project.png) | [project](visual/account/en-dark-project.png) | [project](visual/account/zh-dark-project.png) | [project](visual/account/en-light-project.png) |
| 公开 Client ID 输入 | [client](visual/account/zh-light-client.png) | [client](visual/account/en-dark-client.png) | [client](visual/account/zh-dark-client.png) | [client](visual/account/en-light-client.png) |
| 用户码占位，复制与浏览器分开 | [waiting](visual/account/zh-light-waiting.png) | [waiting](visual/account/en-dark-waiting.png) | [waiting](visual/account/zh-dark-waiting.png) | [waiting](visual/account/en-light-waiting.png) |
| 拒绝打开，保留地址 | [browser](visual/account/zh-light-browser.png) | [browser](visual/account/en-dark-browser.png) | [browser](visual/account/zh-dark-browser.png) | [browser](visual/account/en-light-browser.png) |
| 到期重取 | [expired](visual/account/zh-light-expired.png) | [expired](visual/account/en-dark-expired.png) | [expired](visual/account/zh-dark-expired.png) | [expired](visual/account/en-light-expired.png) |
| 取消返回项目 | [return](visual/account/zh-light-return.png) | [return](visual/account/en-dark-return.png) | [return](visual/account/zh-dark-return.png) | [return](visual/account/en-light-return.png) |
| 成功后立即重开退出键 | [immediate-exit](visual/account/zh-light-immediate-exit.png) | [immediate-exit](visual/account/en-dark-immediate-exit.png) | [immediate-exit](visual/account/zh-dark-immediate-exit.png) | [immediate-exit](visual/account/en-light-immediate-exit.png) |
| 网络组账号卡 | [settings](visual/account/zh-light-settings.png) | [settings](visual/account/en-dark-settings.png) | [settings](visual/account/zh-dark-settings.png) | [settings](visual/account/en-light-settings.png) |
| 长名称和权限不足 | [scope](visual/account/zh-light-scope.png) | [scope](visual/account/en-dark-scope.png) | [scope](visual/account/zh-dark-scope.png) | [scope](visual/account/en-light-scope.png) |
| 滚动到退出 | [signout](visual/account/zh-light-signout.png) | [signout](visual/account/en-dark-signout.png) | [signout](visual/account/zh-dark-signout.png) | [signout](visual/account/en-light-signout.png) |
| 离线保留身份 | [offline](visual/account/zh-light-offline.png) | [offline](visual/account/en-dark-offline.png) | [offline](visual/account/zh-dark-offline.png) | [offline](visual/account/en-light-offline.png) |
| 存储不可读 | [storage](visual/account/zh-light-storage.png) | [storage](visual/account/en-dark-storage.png) | [storage](visual/account/zh-dark-storage.png) | [storage](visual/account/en-light-storage.png) |
| 广场模拟消费者再次确认 | [comment](visual/account/zh-light-comment.png) | [comment](visual/account/en-dark-comment.png) | [comment](visual/account/zh-dark-comment.png) | [comment](visual/account/en-light-comment.png) |

## 已交付页面及桌面演示参照

[render.py](../../../../apps/mobile/tests/render.py) 分六次运行，共 81 张，包含 12 张 Tauri 演示参照。每组按脚本的视口、语言、主题及字号重现，文件名标记了各状态。启动失败、代理不可用、授权丢失、下载不匹配和迟到回执均为固定输入。六组均退出 0。设置窄屏实测网络组同时保留账号状态与代理读取失败的说明和重试。

### 启动、发现与返回（15 张）

[mobile-dark](visual/base/mobile-dark.png) · [mobile-detail](visual/base/mobile-detail.png) · [mobile-failure](visual/base/mobile-failure.png) · [mobile-filters](visual/base/mobile-filters.png) · [mobile-landscape](visual/base/mobile-landscape.png) · [mobile-large](visual/base/mobile-large.png) · [mobile-light](visual/base/mobile-light.png) · [mobile-mine](visual/base/mobile-mine.png) · [mobile-offline](visual/base/mobile-offline.png) · [mobile-overlay](visual/base/mobile-overlay.png) · [mobile-restored](visual/base/mobile-restored.png) · [mobile-search](visual/base/mobile-search.png) · [mobile-unknown](visual/base/mobile-unknown.png) · [tauri-dark](visual/base/tauri-dark.png) · [tauri-light](visual/base/tauri-light.png)

### 设置、外观及来源（19 张）

[mobile-discover-en](visual/settings/mobile-discover-en.png) · [mobile-mine-en](visual/settings/mobile-mine-en.png) · [mobile-narrow-network](visual/settings/mobile-narrow-network.png) · [mobile-narrow-zh](visual/settings/mobile-narrow-zh.png) · [mobile-narrow](visual/settings/mobile-narrow.png) · [mobile-network-en](visual/settings/mobile-network-en.png) · [mobile-network-restored](visual/settings/mobile-network-restored.png) · [mobile-proxy-failure](visual/settings/mobile-proxy-failure.png) · [mobile-quotas-dark](visual/settings/mobile-quotas-dark.png) · [mobile-settings-light](visual/settings/mobile-settings-light.png) · [mobile-settings-ready](visual/settings/mobile-settings-ready.png) · [mobile-settings-tablet](visual/settings/mobile-settings-tablet.png) · [mobile-source-revoked](visual/settings/mobile-source-revoked.png) · [mobile-sources-confirm](visual/settings/mobile-sources-confirm.png) · [mobile-theme](visual/settings/mobile-theme.png) · [mobile-wide-dialog](visual/settings/mobile-wide-dialog.png) · [mobile-wide](visual/settings/mobile-wide.png) · [tauri-dark](visual/settings/tauri-dark.png) · [tauri-light](visual/settings/tauri-light.png)

### APK 候选（9 张）

[mobile-excluded](visual/apk/mobile-excluded.png) · [mobile-landscape](visual/apk/mobile-landscape.png) · [mobile-offline-replaced](visual/apk/mobile-offline-replaced.png) · [mobile-recommended](visual/apk/mobile-recommended.png) · [mobile-selected](visual/apk/mobile-selected.png) · [mobile-unknown](visual/apk/mobile-unknown.png) · [mobile-variants](visual/apk/mobile-variants.png) · [tauri-dark](visual/apk/tauri-dark.png) · [tauri-light](visual/apk/tauri-light.png)

### 下载与身份核验（13 张）

[mobile-cancelled](visual/downloads/mobile-cancelled.png) · [mobile-identity](visual/downloads/mobile-identity.png) · [mobile-landscape](visual/downloads/mobile-landscape.png) · [mobile-large](visual/downloads/mobile-large.png) · [mobile-list-return](visual/downloads/mobile-list-return.png) · [mobile-mismatch](visual/downloads/mobile-mismatch.png) · [mobile-progress](visual/downloads/mobile-progress.png) · [mobile-start](visual/downloads/mobile-start.png) · [mobile-unavailable](visual/downloads/mobile-unavailable.png) · [mobile-unverified](visual/downloads/mobile-unverified.png) · [mobile-verified](visual/downloads/mobile-verified.png) · [tauri-dark](visual/downloads/tauri-dark.png) · [tauri-light](visual/downloads/tauri-light.png)

### 安装授权与确认（14 张）

[mobile-cancelled](visual/installs/mobile-cancelled.png) · [mobile-confirm](visual/installs/mobile-confirm.png) · [mobile-installed](visual/installs/mobile-installed.png) · [mobile-landscape](visual/installs/mobile-landscape.png) · [mobile-large](visual/installs/mobile-large.png) · [mobile-late](visual/installs/mobile-late.png) · [mobile-long-risk](visual/installs/mobile-long-risk.png) · [mobile-long-target](visual/installs/mobile-long-target.png) · [mobile-mine](visual/installs/mobile-mine.png) · [mobile-permission](visual/installs/mobile-permission.png) · [mobile-risk](visual/installs/mobile-risk.png) · [mobile-unknown](visual/installs/mobile-unknown.png) · [tauri-dark](visual/installs/tauri-dark.png) · [tauri-light](visual/installs/tauri-light.png)

### 管理与升级（11 张）

[mobile-dark](visual/updates/mobile-dark.png) · [mobile-landscape](visual/updates/mobile-landscape.png) · [mobile-large](visual/updates/mobile-large.png) · [mobile-light](visual/updates/mobile-light.png) · [mobile-link](visual/updates/mobile-link.png) · [mobile-manage](visual/updates/mobile-manage.png) · [mobile-offline-updates](visual/updates/mobile-offline-updates.png) · [mobile-uninstall](visual/updates/mobile-uninstall.png) · [mobile-update](visual/updates/mobile-update.png) · [tauri-dark](visual/updates/tauri-dark.png) · [tauri-light](visual/updates/tauri-light.png)

## 本地复跑

从仓库根运行。使用新的独立输出目录，避免覆盖保留的结果。脚本依赖带 Chromium 的 Python Playwright。账号脚本只使用展示占位，设备截图另在采集时脱敏。

~~~powershell
$env:DEMO_OUT_DIR='C:/Y10R/demo'
$env:MOBILE_OUT_DIR='C:/Y10R/mobile-dist'
$out='.scratch/android-10-account/evidence/review/visual'
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile build --outDir $env:MOBILE_OUT_DIR
python -B apps/mobile/tests/account_render.py $env:MOBILE_OUT_DIR "$out/account"
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR "$out/base"
foreach ($group in 'settings','apk','downloads','installs','updates') {
  python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR "$out/$group" "--$group"
}
~~~
