# Android 09A-01 · 目标装配与能力快照

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-03](../../android-09-settings/issues/03-sources.md)

## 交付

让同一套移动会话代码能在宿主机用[三组固定场景](../spec.md#能力矩阵)启动，向 React 提供类型化的只读能力快照。页面接入和 APK 操作见 [09A-02](02-browse.md)，设置适配见 [09A-03](03-regression.md)。

- 从 [移动入口](../../../apps/mobile/src-tauri/src/lib.rs) 沿 [Session](../../../apps/mobile/src-tauri/src/session.rs) 和 [设备桥](../../../apps/mobile/src-tauri/src/device.rs) 核对目标依赖与命令装配。由壳提供数据、缓存和日志目录，保留 Android 已有路径。通用会话不依赖 Activity 或 JNI，仍只经 `yezi-core` 获取业务结果。
- 运行平台和构建配置由壳确定。Android 沿用 `BuildConfig.YEZI_INSTALL`，不接受 WebView 指定平台、渠道或授权。按动作区分构建支持、授权状态和探测错误。快照只供展示，执行前由命令入口复核。仅在测试中注入替身。
- 沿用 [06 的确认顺序](../../android-06-install/spec.md#安装顺序)。启动只读构建支持与授权方式，用户确认后才查询安装授权。API 24–25 的全局设置与 API 26 起的本来源设置是两种授权方式，均不代表已经获准。返回时只刷新相关状态，不自动提交。
- 优先复用现有 Rust 与 Tauri 能力。若调整 IPC，同步核对 `build.rs`、`capabilities/main.json`、命令注册、[前端命令](../../../apps/mobile/src/commands.ts) 与 [APK 检查器](../../../apps/mobile/tests/check_apk.py)。请求键用 camelCase，响应与事件字段用 snake_case。仅向本地 main 窗口开放必要命令。

## 验收

- [x] **宿主测试** 宿主验证不依赖移动 SDK。运行 `cargo test --locked -p yezi-mobile --lib`。三组场景都在隔离目录完成离线启动、读取快照和关闭。并发重试只启动一个核心，路径不可写时不回退到桌面目录，关闭后迟到结果不重启会话。
- [x] **独立能力** 用替身模拟「可查询已装应用、安装待授权、卸载不支持」。查询仍可用，用户可主动进入授权流程，卸载不可用。覆盖尚未探测、拒绝、读取失败和成功但无记录，旧请求晚到不能覆盖新结果。
- [x] **命令边界** 浏览版直接请求安装、关联预览、管理或打开安装设置，命令未注册或明确拒绝。安装版在首次授权检查通过后撤权或令复核失败，再请求安装也应被拒绝。允许只读能力复核，断言不创建安装会话、不启动系统交互、不修改已确认记录。恢复授权后仍须用户再次确认，再验证允许路径。
- [x] **事件恢复** 按 [ADR-0041](../../../docs/adr/0041-core-event-ownership.md#恢复顺序)模拟事件滞后和文档重建。只唤醒当前文档重读快照，再对齐增量。旧文档解绑，退出后不再分发。
- [x] **构建** 按[核心指南](../../../docs/guides/android-core.md)检查目标依赖与 ARM64 链接，按能力矩阵核对两版 APK。每版实际注册的命令与同次生成的权限清单、预期白名单一致。若拆分注册表，检查器须覆盖目标实际使用的表，不能只读第一个 `generate_handler!`。记录复用的系统接口和新增手写桥接的必要性。
- [x] **桌面回归** 保持工作区默认成员不变，运行 `cargo test --locked -p yezi-core --test architecture_guards`，对照 [01-05](../../android-01-core/issues/05-regression.md) 复验 Tauri 和 GPUI 的调用边界。分别记录基线差异与未跑项。
- [x] **设备** 分别运行两版 Android 测试包，对照能力矩阵。旋转、WebView 重载和前后台切换不重复创建应用会话或监听器。系统返回依次退出浮层和子页，安全区与键盘边距只应用一次。

## Comments

### 2027-01-01 · 09A 本地开发验证

分诊后按原规格实施。基线 `4e49d3cd`，产品 `12039b9d`，仅本地 dev-android。

三种宿主会话、分目录严格启动、关闭与事件恢复通过。平台由壳确定，启动只取支持与授权方式。独立查询、允许进入授权、禁用卸载，以及复核拒绝、迟到、重放和再次确认见[宿主结果](../evidence/README.md)与[测试名](../evidence/tests.txt)。未新增命令或原生桥方法。

[安装版](../evidence/install.txt)与[浏览版](../evidence/browse.txt)同一产品提交分开生成并检查。两版在 API 36 的前后台、重载、旋转、返回及软键盘实测通过，详见[两渠道观测](../evidence/observations.txt)。ARM64 核心链接通过，架构守卫 29，Tauri 45、GPUI 716，另各补测一次固定 Bun 宿主。无获准 ARM64 真机，未执行 Linux、macOS、Apple 目标和远端 CI。

### 2027-01-01 · 09A 两轮复验

两轮修复 `f1b04542`、`e460bafd`。设置返回限于有效确认，旧读和回查结束后的重放均拒绝。API 24 缺值返回读取失败。未确认摘要风险或换仓时，壳先按核心要求拒绝，不读授权，不向系统交接。核心保留提交复核。三场景宿主 40、核心 435、架构守卫 29、Tauri 45、GPUI 716 项通过，ARM64 链接通过。新增独立文档写回执与关闭测试结果见[测试节选](../evidence/review/tests.txt)。

[安装版](../evidence/review/install.txt)与[浏览版](../evidence/review/browse.txt)分别检查命令、ABI 和权限。API 36 旋转、重载、前后台、浮层、子页与输入法通过。API 24 在 WebView 113 复测两包，52 仅能提示更新。全局开关缺值、拒绝、通过和撤权见[设备观测](../evidence/review/observations.txt)。

[复验记录、构建身份与缺口](../evidence/review/README.md)。固定基线 `4e49d3cd`，本地 dev-android。最终文件位于 C:/Y09AR，早期 C:/Yezi09A 已不可用。未验证 ARM64 真机和 Apple 目标，沿用 08 发布限制。
