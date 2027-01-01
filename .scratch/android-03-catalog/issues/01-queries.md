# Android 03-01 · 复用目录查询和缓存

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-04](../../android-02-shell/issues/04-device.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核按平台查询与离线缓存。

## 交付

核对平台过滤与分页顺序，复用首页、搜索、详情和收藏门面。新增公共能力先在核心覆盖契约，再接入需要该能力的壳。

## 验收

- [x] 平台筛选发生在分页前。全部、空选择、无匹配和离线状态能区分。
- [x] 固定跨仓发布与过期缓存样本，确认来源、缓存和桌面查询结果。

## Comments

### 2027-01-01 · 共享查询与缓存通过

基线 `db393e25`，被测 `45150aea`。Windows 10 x64 MSVC、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7。[完整环境、失败复验与设备记录](../evidence/README.md)。

- 核对 Tauri `generate_handler!` 的 152 个命令。`commands.rs` 中 search_apps、get_category_apps、get_latest_catalog_apps、get_featured_page 进入 catalog()，get_app_details 进入 detail()，get_favorites 与 toggle_favorite 进入 social()。GPUI 对应入口为 `stores/app_store/{catalog,library}.rs`、`views/{categories,latest,featured}` 与 `modals/app_detail`。三端共用目录检索、详情决议和收藏存储，桌面默认筛选与同仓请求次数不变。
- 开发中 `cargo test --locked -p yezi-core --lib -- catalog_browse catalog_feed catalog_search::tests::paginate` 通过 16 项。最终 `cargo test --locked --workspace` 通过 2,841、失败 0、忽略 58，含架构守卫 29、移动壳 13、目录查询新增 4。固定数据让前 20 项均为 Windows，验证 Android 在分页前交叉筛选、全选、空选择、多端并集、无匹配、查询失败、桌面排序和首页回退。[模拟器离线 IPC](../evidence/emulator/probe.txt)确认分页与无匹配有别于请求失败。
- `cargo test --locked -p yezi-core --lib browse_detail` 5 过，`cargo test --locked -p yezi-catalog --lib --quiet` 599 过。固定 HTTP + SQLite 验证有效发布仓、同一发布的 UTC 日期与说明、ETag、过期重开和换仓。首次发现换仓后旧正文被判过期详情，已修复，覆盖重新取新仓发布。Windows Temp 下的便携启动测试失败，隔离根移出 Temp 后同一二进制与工作区均通过。
- `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo build --locked -p yezi-tauri -p yezi-gpui` 通过。桌面源码与基线相同，`pnpm --dir apps/tauri check` 198 文件、2,591 过、1 跳过，`pnpm --dir apps/tauri build` 通过。含 Tauri IPC 详情和分页失败、GPUI 空平台、搜索迟到、收藏失败保留及前端筛选测试。未跑默认忽略项、Linux/macOS 与远端 CI，无对应宿主且禁止推送。外网不作验收依赖。

### 2027-01-01 · 两轮复验通过

固定基线 `db393e25`，开发 `eda9a460`，修复 `d4a46ea5` 与 `692642f5`。Windows 10 x64 MSVC、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7。[双轴发现](../evidence/review/review.md)和[完整命令及失败复验](../evidence/review/README.md)。

- 核对 Tauri 152 个注册项和 commands.rs 搜索、分类、最新、精选、详情与收藏，GPUI stores/app_store/{catalog,library}、views/{featured,categories,latest}、modals/app_detail。两端仍经 catalog、detail、social。移动壳通过同一核心按平台和分类过滤，由 browse_prefix 在单次查询中取前 N 页。详情回写排名变化不再造成跨页漏项。[飞行模式 IPC](../evidence/review/emulator/probe.txt)前缀为 20 和 40，全部、空选择、无匹配及失败分开。
- `cargo test --locked -p yezi-core --lib browse_detail` 最终 6 过，覆盖换仓、空版本、确认空发布、TTL、过期、超时和只读库。修前确认空发布重开得到 Unavailable，修后返回 Empty 且未新增请求。图标按规范标识在线重验，超时回退，离线只读。
- `cargo test --locked --workspace` 首次在仓库内 demo 生成的 SVG 触发架构守卫，移到仓库外后 2,844 过、0 失败、58 默认忽略。守卫 29 过，原有 2,841 个通过项无缺失。fmt、全工作区 clippy -D warnings、双桌面默认构建通过。桌面前端未修改，在 eda9a460 的 `pnpm --dir apps/tauri check` 2,591 过、1 跳过，build 通过。未跑默认忽略、跨系统或远程 CI，限本机 Windows 和隔离数据，未推送。
