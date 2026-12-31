# 07 浏览器移动视口对照

移动源码 `920eea82`。Tauri Demo 构建时为 `ccb00915`，两轮修复未改动桌面前端。Node 24.14.0、pnpm 10.33.0、Vite 6.4.3、Python 3.13.0、Playwright 1.56.0、Chromium 141.0.7390.37。脚本拦截请求，只返回本地构建资源、种子与固定 IPC。此处的触控、返回和状态切换证明浏览器交互，原生会话另见[模拟器](../emulator/README.md)。

```powershell
pnpm --dir apps/mobile check
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR
python -B apps/mobile/tests/render.py $env:DEMO_OUT_DIR <独立输出目录> --updates
```

DEMO_OUT_DIR 和 MOBILE_OUT_DIR 均指向仓库外独立目录。前序场景另用 `--installs`、`--downloads`、`--apk` 与无选项分别执行。首次批处理把选项拆成单字符，识别出只跑了默认场景，停止该批次并用显式参数及全新输出目录重跑。仅保留重跑结果。

- 1280 × 860 的 Tauri [浅色](tauri-light.png)和[深色](tauri-dark.png)对照手机 390 × 844 [浅色](mobile-light.png)、[深色](mobile-dark.png)。同用新芽、平铺行、单色图标、品牌色版本箭头、锁和更多入口。手机底栏可触达，失败信息和有限查询状态独立换行。[窄屏大字号](mobile-large.png)为 320 × 568、140%，长包名在行内省略，完整值可从管理弹层查看。
- [离线](mobile-offline-updates.png)仍显示旧版本和待核对结果，检查和更新按钮禁用。固定输入中 1 个请求失败、1 个请求受限，角标显示 2。单独的 DOM 测试核对按钮可访问描述，未运行 TalkBack 语音。
- [手动关联](mobile-link.png)、[管理](mobile-manage.png)、[卸载确认](mobile-uninstall.png)均可返回，不触发未确认操作。[更新](mobile-update.png)展示相同版本名和 #41 → #42，来源改变须额外确认。[横屏](mobile-landscape.png)为 844 × 390，内容可滚动，勾选后确认可用，取消和重试不复用勾选。脚本对可见控件做 44 × 44 CSS px、滚动可达和横向溢出断言。

五组脚本均通过。前序保留 [03 离线目录](03-offline.png)、[04 离线时同名构建资产替换](04-offline-replaced.png)、[05 返回长任务列表](05-list-return.png)和 [06 关窗后迟到错误](06-late.png)。
