# ADR-0044 Android 应用身份、启动图标和薄壳

状态为已采纳。关联 [工作区](0038-client-workspaces.md)、[新芽图标](0032-single-scheme-sprout-brand-icon.md)、[界面](0040-neutral-flat-interface.md) 和 [核心事件](0041-core-event-ownership.md)。

共享移动会话、平台能力与跨目标验证遵循 [ADR-0045](0045-mobile-platform-boundaries.md)。

## 身份与品牌

Android 正式应用 ID 采用 `com.yezi.mobile`。开发和调试安装使用 `com.yezi.mobile.debug`，显示名为「叶子测试」。后缀在 Tauri 的 `bundle.android.debugApplicationIdSuffix` 声明，使 CLI 启动目标和 Gradle 安装身份一致。Kotlin 命名空间及 JNI 类名始终为 `com.yezi.mobile`。签名和发布渠道独立决定。

启动器与 Tauri 桌面稳定版同用白底绿色新芽。Gradle 将 `assets/brand/icons/android` 直接加入主资源目录。API 24–25 取对应密度的 PNG，API 26 起用前景、白底分层的自适应图标，由系统裁剪外形。调试版用名称区分，保留品牌色，不提供主题单色蒙版。应用内直接引用 `assets/brand/app-icon-small.svg`。图标随根 `pnpm icons` 一起生成。

## 运行边界

最低 API 24 可直接使用应用的私有 dataDir，目标与编译 API 为 36。Tauri 的 `main` 窗口承载独立 React 入口，复用桌面令牌、布局变量、标题、角标和弹窗组件。Activity 消费系统栏、挖孔和输入法边距。WebView 历史按浮层、设备页、首页分层，根页交回系统。

每个应用实例持有一个会话。首次快照调用在阻塞池解析私有目录、启动共享核心并接上 `CoreEventStream`。关闭通用后台任务，先经核心门面读本地目录，再由会话合并刷新请求。已完成的刷新状态跨 WebView 保留，用户可显式重试。恢复联网时只重试失败的请求，沿用核心同步周期。清单变化和事件滞后只唤醒当前文档重读，不传入目录正文或脚本参数。离开文档时同步移除监听，避免在已销毁的文档上等待 IPC 回执。

Android 构建只打入内置系统桥和共享核心的移动目标依赖。数据、日志位于 `files/yezi` 下，缓存位于 `cache/yezi`。禁止备份。应用文件不向其他应用开放，两处由用户主动触发的例外是：把发布文件写入用户在系统选择器中指定的文档，以及复制图片时经 FileProvider 临时授权剪贴板读取 `cache` 下的单个副本。系统版本与 ABI 通过 APK 内置 Kotlin 类读取。安装版仅声明共享种子中的有效 Android 包名，使用私有接收器保留系统会话回执。来源授权由系统管理，浏览版不请求安装权限。网络状态权限用于让 WebView 在断网时暂停自动刷新。构建和验证见[移动壳指南](../guides/android-shell.md)。
