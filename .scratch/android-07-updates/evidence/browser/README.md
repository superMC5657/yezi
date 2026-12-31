# Android 07 浏览器验收

2027-01-01，Windows x64，开发基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`。被测实现的提交号见 [07-01](../../issues/01-inventory.md)、[07-02](../../issues/02-check.md)、[07-03](../../issues/03-upgrade.md) 的 Comments。Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Vite 6.4.3、Python 3.13.0、Playwright 1.56.0、Chromium 141.0.7390.37。

## 复验

在仓库根目录执行。用独立临时目录避免修改网站的 Demo 或设备构建目录。Playwright 拦截页面请求，只提供本地构建文件，其余请求中止。桌面为 Tauri Demo，手机使用固定 IPC 和自有样例数据。截图仅验证渲染与交互，不能证明 Android 包可见性、系统安装及卸载结果、真实网络流量或真机兼容性。

```powershell
$env:DEMO_OUT_DIR = Join-Path $env:TEMP ("yezi-07-demo-" + [guid]::NewGuid())
$env:MOBILE_OUT_DIR = Join-Path $env:TEMP ("yezi-07-mobile-" + [guid]::NewGuid())
pnpm --dir apps/mobile check
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-07-updates/evidence/browser --updates
```

- 类型检查、6 个文件 123 个用例通过，含 12 个管理与检查用例、35 个安装用例。覆盖检查期间保留快照、迟到结果、换仓、部分失败、无候选、清单变更后本地重读、取消关联保留收藏、系统返回和预览失效。来源变更和缺少官方摘要须分别确认。
- 两端构建通过，Demo 有分块体积提示。移动固定响应脚本检查了可见按钮至少 44 × 44 CSS px、滚动可达、无横向溢出与返回行为。`--updates` 通过。另在独立输出目录依次执行 `--installs`、`--downloads`、`--apk` 及无可选参数的前序场景，均通过。
- 开发期间的失败包括类型检查提示异步回调的目标可能为空、一个 jsdom 用例同时匹配隐藏列表和当前弹窗、浏览器夹具把空请求对象视为携带参数，以及在页面上下文直接读取了初始化脚本的局部变量。修正目标收窄、限定弹窗断言、核对空参数键集并读测试页的会话存储后重跑。

## 目视检查

- 对照 1280 × 860 的 Tauri [浅色](tauri-light.png)和[深色](tauri-dark.png)，390 × 844 的手机[浅色](mobile-light.png)与[深色](mobile-dark.png)沿用新芽品牌、平铺应用行、单色图标、版本箭头、更新按钮和更多菜单入口。手机保留底部导航，异常状态独立换行。[320 × 568、字号 140%](mobile-large.png)下长包名在行内省略，在管理弹窗中可完整查看。
- [关联](mobile-link.png)显示源码仓、发布仓、包名、版本码和签名。返回未触发关联，确认后才加入列表。手动检查本身没有创建下载或安装请求。部分失败保留上次版本，受限与移除分别呈现。
- [管理](mobile-manage.png)和[卸载前确认](mobile-uninstall.png)使用统一弹窗。返回没有发起卸载。取消关联后收藏仍可打开。
- [更新确认](mobile-update.png)并列显示相同的 2.0 版本名和不同版本码 #41、#42。检查和选包之间切换发布仓，须重新确认来源。[横屏 844 × 390](mobile-landscape.png)可滚动查看并勾选，操作区可触达。模拟取消后原安装记录仍为 #41，重试默认未勾选。
