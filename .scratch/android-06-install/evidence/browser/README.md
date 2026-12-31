# Android 06 浏览器验收

2027-01-01。基线 `7ac3a03e6217cb4f107684a07ef9a386f1e21aa1`，检查本阶段移动前端。被测提交见[工单记录](../../issues/01-consent.md)。Windows x64，Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Vite 6.4.3、Python 3.13.0、Playwright 1.56.0、Chromium 141.0.7390.37。

## 复验

在仓库根目录执行。浏览器拦截所有请求，只提供本地页面和固定响应。桌面 Demo 的 `handle_deep_link` 固定返回打开 LocalSend 安装确认的动作，渲染走 Tauri 的 `InstallConfirmDialog`。未点击桌面确认按钮。移动端使用隔离样例的模拟 IPC。截图不证明系统授权、安装结果、真机恢复或真实发布来源。

```powershell
$env:DEMO_OUT_DIR = Join-Path $env:TEMP ("yezi-06-demo-" + [guid]::NewGuid())
$env:MOBILE_OUT_DIR = Join-Path $env:TEMP ("yezi-06-mobile-" + [guid]::NewGuid())
pnpm --dir apps/mobile check
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR
python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-06-install/evidence/browser --installs
```

类型检查和 94 项测试通过，含新增 18 项安装交互测试。首轮两项因 jsdom 未创建上一级「我的」历史记录而找不到标题，补齐测试导航后通过。两端构建通过，Demo 有分块体积提示。脚本在移动视口检查按钮至少 44 × 44 CSS px、无横向溢出、滚动可达和返回行为。在独立临时目录另跑无参数、`--apk`、`--downloads` 三组前序场景通过。

## 目视对照

- Tauri 1280 × 860 [浅色](tauri-light.png)、[深色](tauri-dark.png)与手机 390 × 844 [确认目标](mobile-confirm.png)、[无官方摘要](mobile-risk.png)共用中性遮罩、圆角面板、键值列表和按钮层级。手机保留底栏操作区，正文可滚动。
- [横屏 844 × 390](mobile-landscape.png)、[320 × 568 大字号 140%](mobile-large.png)可滚动查看并勾选风险。大字号文件名完整折行，检查文件名元素无横向截断。
- [授权用途](mobile-permission.png)允许退出。模拟拒绝和授权两次返回，均未增加安装请求次数，风险勾选均重置。[取消后重试](mobile-cancelled.png)需重新确认。
- 重载后[待确认](mobile-unknown.png)可手动查询，未发起安装。收到已核对快照后显示[安装结果](mobile-installed.png)，[我的应用](mobile-mine.png)出现一条记录，双字中文图标可读。
