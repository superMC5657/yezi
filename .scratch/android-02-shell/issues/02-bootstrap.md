# Android 02-02 · 接入沙盒、启动快照和事件

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-01](01-workspace.md)

## 交付

由移动壳解析应用私有目录，调用共享运行时。将首批本地目录、重试、重订阅和启动错误呈现给 React。

桌面行为参照 `get_startup_snapshot`。按 01 的公共快照契约保留缺失字段与空列表的区别，避免用空列表覆盖已加载的数据。

## 验收

- [x] 首次飞行模式启动能读种子，清空缓存保留数据库。
- [x] 旋转、WebView 重建和重复返回前台不产生重复订阅。路径错误及网络延迟均能恢复。

## Comments

### 2027-01-01 · 沙盒、快照与恢复通过

被测 `d6ffb473`，最终 `9d6bd1bd` 只调整 Kotlin 系统栏。Windows 10 x64 MSVC、Rust 1.101.0、pnpm 10.33.0、Node 24.14.0、Vitest 3.2.7。Tauri 桌面 lib.rs → commands::get_startup_snapshot，GPUI main.rs → AppStore::load_startup_snapshot，均到 CoreRuntime::startup_snapshot，事件分别由 event_bridge 和 app_runtime 消费 CoreEventStream。移动会话复用同一入口和 catalog() 门面，先取本地首批，再按需异步同步。

- `cargo test --locked -p yezi-mobile --lib session::` 7 项通过，工作区再验全部通过。临时目录真实核心和 SQLite 验证路径出错、原生目录回调超时及迟到、重试、删缓存后重开、并发初始化只建一次、事件积压恢复、关闭取消、固定刷新超时与失败、同一请求合并、WebView 退出后继续工作。确认未知字段省略，权威空列表序列化为 []。
- `pnpm --dir apps/mobile check` 类型检查和 7 项测试通过，覆盖本地读取先于网络、缺字段保留、空数组清空、旋转/前台/重载与过期结果、设备超时、恢复联网。早期异步解除订阅在 Page.reload 时出现 runCallback 错误，改为只向当前文档发送固定的无载荷信号，页面同步解绑。最终同一 PID 3619 重载无该错误且路径只各解析一次。
- [Android 16 API 36 x86_64、WebView 133 记录](../evidence/emulator/README.md)含新装离线读 433 条中的 12 条、回收后重开、网络恢复到 437 条及再次离线持久化。较早隔离构建 84d9e3f9 另测 Android 设置清缓存到 0 byte 而数据库保留、路径冲突后同进程重试成功。失败后首次重试走 HTTPS 镜像成功，官方地址直连未验证成功。未在 ARM64 真机运行。
