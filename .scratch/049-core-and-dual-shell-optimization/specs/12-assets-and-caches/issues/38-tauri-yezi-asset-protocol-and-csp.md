# Issue 38 · 在 `icon_codec.rs` 注册沙箱 `yezi-asset` 协议与 CSP 更新

Status: resolved
Blocked by: 01, 13

[S12 · 本地资产协议、色调与分页缓存](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）。直接后续为 [39](39-tauri-web-asset-url-and-icon-ready-direct.md)。

## 目标与复现输入

`apps/tauri/src-tauri/src/icon_codec.rs:16-165` 当前对每次命令响应中的每个图标文件执行 2 次 `std::fs::canonicalize` + 全量读盘 + Base64 编码 + JSON 字符串序列化。全量加载 366 个精选目录应用或高频刷新列表时，产生大量无谓 CPU 编解码与多 MB IPC 负载。

## 生产入口

- `apps/tauri/src-tauri/src/icon_codec.rs:1-203`
- `apps/tauri/src-tauri/src/lib.rs:20-54`
- `apps/tauri/src-tauri/tauri.conf.json:31-34`
- `crates/yezi-core/tests/architecture_guards.rs:495-526`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **严格维持 7 文件白名单**：所有协议编码与处理器实现直接落在 `icon_codec.rs`，不新增 `.rs` 文件。
2. **预规范化白名单根目录与 URL 构造**：
   - 在 `icon_codec.rs` 定义 `AssetRoots { icons_dir_canon: PathBuf, cache_dir_canon: PathBuf }`，于启动时一次性规范化（目录尚不存在时惰性初始化）；
   - 实现 `path_to_asset_url(path: &Path, scope: AssetScope, roots: &AssetRoots) -> Option<String>`：仅当规范路径严格位于对应根目录内且为文件时，生成短协议 URL（Windows：`http://yezi-asset.localhost/{icons|cache}/{rel}?v={content_version}`；macOS/Linux：`yezi-asset://localhost/{icons|cache}/{rel}?v={content_version}`；URL 编码相对路径段，确保强制刷新/图标轮换时可击穿浏览器缓存）。
3. **沙箱自定义协议处理器**：
   - 在 `lib.rs` 通过 `.register_asynchronous_uri_scheme_protocol("yezi-asset", ...)`（或阻塞池分发，避免在主线程读盘）挂载协议；
   - 严格校验请求路径：拒绝 `..`、绝对路径、反斜杠、未知前缀与符号链接逃逸，确认 `canon_path.starts_with(&root)` 且 `is_valid_image(&bytes)`；
   - 合法请求返回 `200 OK`、`Content-Type: <detect_image_mime>`、原始二进制字节体，以及静态图标长缓存头 `Cache-Control: public, max-age=31536000, immutable`（配合 query 版本号失效）；非法请求返回 `403`/`404` 空体。
4. **更新 CSP**：更新 `tauri.conf.json:32` 的 `img-src` 放行 `yezi-asset: http://yezi-asset.localhost`，继续保留 `data:` 以兼容 Demo 与内联资源，严禁放开 `http:`/`https:` 外网直连（遵守 ADR-0025）。

使用可区分同长度替换的内容版本。禁止任意路径读盘与活动内容执行，避免校验路径后再打开不同文件。

## 实施验收清单

- [x] `icon_codec` 单测覆盖：合法 `icons`/`cache` 图片返回 `200` + 正确 MIME + 原始字节；`../` 路径穿越、符号链接逃逸根目录、非图片文件（如 `.txt`/`.html`）、未知 scope 全部返回 `403`/`404`。
- [x] `cargo test --locked -p yezi-core --test architecture_guards` 通过（`src-tauri` 7 文件白名单零变更）。
- [x] `cargo test --locked -p yezi-tauri` 全部通过。
- [x] 验证同长度图标替换、编码路径绕过、非图片、跨根路径以及三平台 URL 形态。

## 边界与交付

本单先注册协议并可保留旧 `path_to_data_uri_in_dir` 过渡供单测对照，39 完成全量切换后清理无用 Base64 编码路径。

## Comments

- 38 冻结候选以 `7551b2b296987bb3921143e8f3cabdeccf1975f0` 为基线，只改现有 `icon_codec.rs`、`lib.rs`、Tauri CSP 及本壳依赖。锁文件在独立候选由 Cargo 生成，不覆盖其他工单的未提交依赖。未增加 Tauri Rust 文件，也未提前切换 39 的 IPC 结果。
- 协议只允许 `<data>/icons`、`<cache>/assets` 中的普通单链接文件；动态临时徽章、通用缓存其他子目录不进入 immutable 协议。根目录句柄惰性重试初始化，后续每级拒绝符号链接，直接在同一已打开文件上检查版本、大小和 MIME，再返回字节。SVG 只接受静态结构白名单，无 DTD、活动/网络引用，且独立响应带 sandbox/CSP/nosniff。应用 CSP 只给图片增加协议与 Windows localhost 源。
- 平台 URL 形态为代码级模拟：Linux/macOS `yezi-asset://localhost`，Windows `http://yezi-asset.localhost`，锁定 Wry 在调用 Rust handler 前将 Windows 形式还原为自定义 scheme。未启动 Linux、Windows 或 macOS 的真实 WebView；下面的 Linux Tauri crate/IPC 与架构门禁不等于原生 WebView 回环。
- Dot Linux 的轻量 Rust 夹具从同一 `icon_codec.rs` 抽取实际根/路径/响应逻辑和同一组测试（不包含 Tauri 注册回调），7/7，无忽略或过滤。覆盖双根真实 PNG 原字节和 MIME、同长度且保留 mtime 的原子替换、旧 URL 不误缓存、路径/链接/体积/非图片拒绝及三种 URL 形态。
- 相同 366 张临时合成 PNG（每张 49,363 B）交替测 31 轮，旧生产 Base64 编码和 JSON 序列化为 24,099,271 B，短 URL JSON 为 23,059 B（减少约 99.90%）；IPC 构造中位 177.305 ms → 1.923 ms。首次打开各 URL 的 18,066,858 B 原始响应单独计量，不含在 IPC 构造时间内。数据为该合成 Linux 夹具，不是原生 WebView 页面或端到端时间。
- 同一轻量夹具通过 Linux 严格 Clippy，以及 `x86_64-pc-windows-gnu --all-targets` 交叉类型检查。后者不启动 Windows WebView；也未实际运行 macOS。

- 组合冻结树 `b56995f810616c436966c5ea2fdedc42c72afeb4`（02/05/07/42/38）逐字节与文件模式核验 1,919 项；其中 `icon_codec.rs` 与 38 独立候选一致（SHA-256 `f936142d0469233192c64ae2e8c82c59250ec05813486128ea8be1d2909be370`）。Dot Linux、Rust 1.100.1：真实 Tauri `--all-targets` check、严格 Clippy、全树格式均 exit 0；架构 15/15，7 文件白名单不变；真实 Tauri crate 的 38 专项 7/7（焦点运行过滤 7 个非 38 库测试）；完整库套件同样包含这 7 项。
- 默认宿主的完整 Tauri 测试原跑 exit 101：仅既有 `manual_archive_ipc::linux_portable_ipc_reopens_installs_updates_and_recovers` 遇包管理归属不可验证；协议与其他 IPC 当时均通过。原始失败保留，不改断言。用同一树同四个已核验 SHA 的测试二进制，经 01 验证的私有真实 dpkg runner 整套单线程复跑 exit 0，17 passed / 0 failed / 0 ignored / 0 filtered；隔离库同时证实已注册包正例和独立文件无归属反例。未启动浏览器或宣称 Windows/macOS 原生通过。
- 实现与关联验证提交：`f89e0ab1`、`06b71b07`。
