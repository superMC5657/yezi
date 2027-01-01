# Android 02-02 · 接入沙盒、启动快照和事件

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-01](01-workspace.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核沙盒注入与冷启动快照。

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

### 2027-01-01 · 启动、断网和恢复复验通过

固定基线 `abfa0fe8`，被测 `56ae5083` → `2e396416` → `d192a8ff`。Windows x64、Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7。Tauri commands 与 GPUI AppStore 均调用 CoreRuntime::startup_snapshot，两壳从 CoreEventStream 恢复。移动会话继续使用同一快照、事件流和 catalog() 门面。

- 第一轮新增 4 项前端测试在修复前失败，含来源标签、首次快照前断网、离线重试失败后复网及迟到失败。第二轮新增 2 项在修复前失败，覆盖文档恢复中先收到联网事件，以及刷新在途时断网后才收到成功。最终 `pnpm --dir apps/mobile check` 13 项与类型检查通过。首次读取完成前无网络动作，离线可立即看本地内容和重试，重连等待在途请求结束。
- `cargo test --locked -p yezi-mobile --lib` 10 项通过。覆盖临时数据库、原生路径超时与迟到、快照缺字段与空列表、并发初始化、单订阅与滞后、刷新超时、重连重试失败回执、合并在途请求和关闭。启动、手动及复网经 CMD 表和 tauriInvoke 只传一个 reason，只有手动操作强制同步。
- Android 16 x86_64 隔离模拟器全程飞行模式，真实 APK [首启](../evidence/review/cold.png)后点重试。PID 2989 日志 `failed=1 updated=false count=433 ms=5 force=true`。仅在调试 WebView 模拟 online 事件和在线读数，随后 `failed=1 updated=false count=433 ms=7 force=false`，证明核心收到第二次请求，[失败保留 12 条](../evidence/review/simulated.png)。重载后恢复系统离线读数。成功响应由固定夹具验证，本轮未连接外网或验证 TLS。
- Android 设置只清本次调试包缓存，[225 kB](../evidence/review/cacheBefore.png) 降到 [0 byte](../evidence/review/cacheAfter.png)，用户数据保持 6.66 MB。用 run-as 在空缓存中放入同名空文件 cache/yezi，PID 3626 [显示路径错误](../evidence/review/pathError.png)。仅移除本次空文件，点重试后同一 PID 读出 12 条并重建缓存目录。`adb shell run-as com.yezi.mobile.debug ls -li files/yezi/yezi.db` 的 inode 352554 未变。无 ARM64 真机。
