# Android 02 · 移动壳与设备启动

[总规格](../android-client/spec.md) · 前置 [01 核心解耦](../android-01-core/spec.md) · [下一步 03](../android-03-catalog/spec.md)

## 后续回归

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，由 [09A-01](../android-09a-platform/issues/01-capabilities.md) 承接。共用会话与 Android 原生入口分离，启动与返回行为用真实系统和宿主替身分别验证。

## 实施工单

- [01 · 建立独立移动工程](issues/01-workspace.md)
- [02 · 接入沙盒、启动快照和事件](issues/02-bootstrap.md)
- [03 · 验证内置 Kotlin 调用和命令权限](issues/03-native.md)
- [04 · 在设备验收启动与返回](issues/04-device.md)

**交付目标**　从桌面图标启动一个真实的 Tauri 2 + React Android 应用。飞行模式首次启动也能展示来自共享核心的目录条目。此时无需安装其他应用的权限。

## 工程与运行方式

1. 补充 [ADR-0038](../../docs/adr/0038-client-workspaces.md) 的工作区约定，以及 [ADR-0032](../../docs/adr/0032-single-scheme-sprout-brand-icon.md) 要求的移动图标决策。记录包名、最低与目标 API、JDK / Gradle / SDK / NDK 兼容组合和可复现命令。测试包与正式包身份分开。
2. 在 `apps/mobile` 设置独立 React 入口、移动 Tauri 配置、Android 工程与 Rust 薄壳。移动入口生成 Android 所需的 `cdylib`。加入 pnpm 与 Cargo 工作区，保留两个桌面默认成员和根脚本目标。桌面开发、测试和发布无需安装 Android SDK。
3. 移动壳注入私有目录，挂载一个核心实例和一条事件订阅。启动成功后通过目录门面读种子，再异步刷新。旋转、返回前台或重建 WebView 时重读快照并解除过期订阅，避免重复运行时和重复写入。
4. React 只经封装后的命令模块调用核心。请求使用 camelCase，响应和事件使用 snake_case。移动壳按需注册命令，禁止开放任意路径、任意 URL 下载、进程执行或桌面命令。远端内容不得拥有本地命令权限。
5. 用一个只读的设备信息调用验证 Kotlin 往返，返回系统版本和设备 ABI 列表。Kotlin 代码随 APK 构建，接口只在壳内使用。参考 [Tauri 的 Android 原生调用方式](https://v2.tauri.app/develop/plugins/develop-mobile/)。不引入叶子插件运行时。

## 最小界面

冷启动显示载入状态，随后展示本地应用名称和数据来源。离线显示本地内容与重试入口。初始化失败显示错误和重试，不停在空白页。系统返回先关闭浮层，再回上页，根页交还系统。文字、滚动区和操作按钮避开系统栏与键盘。

## 验收

- [x] 用移动壳自己的目录运行 `pnpm exec tauri android dev` 和 `pnpm exec tauri android build --debug --apk --target aarch64`。记录生成文件和设备安装结果。桌面根命令不指向移动壳。
- [ ] ARM64 真机冷启动及离线重启通过。模拟器用于补充验证。旋转、前后台往返、进程被系统回收后重开，无重复订阅或状态覆盖。
- [x] 模拟路径初始化失败、Kotlin 调用失败、刷新超时与旧响应迟到。设备能力未知时仍可浏览。
- [x] 检查合并后的 Manifest、包内资源和 Tauri 命令列表。无安装权限、全量包查询、外部存储访问、桌面更新器、Bun 或插件资源。桌面两壳独立构建通过。
