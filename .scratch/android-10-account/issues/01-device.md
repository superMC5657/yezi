# Android 10-01 · 设备码登录与浏览器返回

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09A-03](../../android-09a-platform/issues/03-regression.md)

## 交付

支持账号入口、默认与自定义 Client ID、复制用户码、打开系统浏览器和继续轮询。保持单个有效尝试，遵守轮询间隔、降速及连续错误处理。

桌面行为参照 `oauth_device_start`、`oauth_device_poll`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [x] 窄屏和大字号下用户码完整可读，复制与打开浏览器可分别操作。过期时以重新获取替换等待状态。
- [x] 模拟浏览器不可用、拒绝打开和重复返回，保留可用的手动验证信息，不能重复启动轮询。
- [x] 等待、拒绝、过期、取消和断网分别可恢复。旋转或重复点击不增加轮询。
- [x] 旧登录完成不能覆盖第二次尝试，进程重建无法恢复时清晰提示重新登录。

## Comments

### 2027-01-01 · Android 10 本地开发验证

按原票分诊并实现。固定基线 `1cf77df7`，产品 `71981d42`，测试 `7d99bb8e`、`3c7d989a`。Tauri 与 GPUI 均经 OAuthFacade 的 `oauth_device_start`、`oauth_device_poll`。移动设备先显示用户码，可独立复制与调用系统浏览器。核心固定 Client ID、尝试、过期时间与轮询间隔，WebView 不接触设备凭据。进程重启只读中断标记。

[API 36 两渠道](../evidence/device.md) 的隔离回放实测三击、旋转、重载、两次外部往返、禁用浏览器后手工地址、复制回执、拒绝、超时、连续断开十次、取消及过期重取。模拟授权与配额，系统交互由模拟器执行。迟到成功不能覆盖下一次尝试。原样包在 [API 24](../evidence/api24.md) 和 API 36 实测离线失败与输入。[双语大字号截图](../evidence/visual.md)覆盖 320 × 568、150%、字号 16 和深浅色，用户码使用等宽占位。打开被拒、超时及无桥见[宿主与 Kotlin 测试](../evidence/tests.txt)。

[提交、APK 摘要与复验范围](../evidence/README.md)。Android 异步命令首次目标编译失败已修。未进行真实授权或 ARM64 设备验证。

### 2027-01-01 · 10 两轮复验与集成

固定基线 `1cf77df7`，两轮修复 `83b04f9f`、`23c6bc98`。从启动前的取消到恢复中的旧读取，核心按代次和开始请求识别同一次尝试。十次失败后停止轮询并保留未过期用户码，过期或重新获取时清除。可分别关闭复制和浏览器能力，均缺失时仍有手工地址。回归覆盖先取消再收到开始、反向顺序、旧代次和只读到期。复制成功不改按钮文字，对勾和读屏名称 1.5 秒后恢复。

[规范与规格发现、双桌面及未跑项](../evidence/review/README.md) · [宿主与替身测试](../evidence/review/tests.txt) · [原样及回放包](../evidence/review/apk.md) · [设备实测、模拟和限制](../evidence/review/device.md) · [中英文视觉回放](../evidence/review/visual.md) · [截图摘要](../evidence/review/sha256.txt)。原样包均为本地调试身份，沿用 08 发布限制。
