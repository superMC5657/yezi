# Issue 39 · 切通前端协议 URL、`IconReady` 直出与移除大块 Base64 堆缓存

Status: needs-triage
Blocked by: 02, 16, 17, 38

[S12 · 本地资产协议、色调与分页缓存](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[16](../../05-tauri-render/issues/16-tauri-icon-store-o1-and-viewport-gate.md)（S05）、[17](../../05-tauri-render/issues/17-tauri-markdown-inplace-and-list-hotpaths.md)（S05）、[38](38-tauri-yezi-asset-protocol-and-csp.md)。直接后续为 [40](40-core-icon-tone-persistence.md)、[41](41-core-typed-search-starred-enrich-caches.md)。

## 目标与复现输入

1. `commands.rs` 中 14 个 `with_icons(...)` 命令与 `fetch_or_cache_asset_url` 仍通过 `icon_codec` 返回 Base64 `data:` URI；`event_bridge.rs:60-74` 在转发 `CoreEvent::IconReady` 时丢弃 `payload.path`，迫使前端再发一次 `get_or_fetch_icon` IPC 读盘回传。
2. Tauri 前端 `assetCache.ts:14-15` 与 `iconStore.ts` 假设已缓存本地图片恒以 `data:` 开头，并在 JS 堆允许缓存最高 48M chars（约 96 MB UTF-16）的 Base64 字符串。

## 生产入口

- `apps/tauri/src-tauri/src/{icon_codec.rs,commands.rs,event_bridge.rs:60-74}`
- `apps/tauri/src/services/{iconStore.ts,assetCache.ts:1-264}`
- `apps/tauri/src/components/AppIcon.tsx`
- `apps/tauri/src/utils/{sanitize.ts,sanitize.test.ts}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **全量切换至 `yezi-asset` 协议 URL**：
   - `icon_codec.rs` 全部 `adapt_*`、`TauriIconCycleResult::from_core`、`get_or_fetch_icon`、`fetch_or_cache_asset_url` 改为调用 `path_to_asset_url` 返回轻量协议 URL（不再读盘编码 Base64）；
   - `event_bridge.rs` 在转发 `CoreEvent::IconReady` 时，直接把 `payload.path` 转换为可选 `local_url: Option<String>` 随 `yezi://icon-ready` 下发，前端命中后零额外 IPC 直接展示。
2. **前端统一协议判定与瘦身堆缓存**：
   - 新增统一辅助函数 `isResolvedLocalAssetUrl(url: string): boolean`（识别 `yezi-asset://`、`http://yezi-asset.localhost/` 与 `data:`），替换 `iconStore.ts`、`assetCache.ts`、`AppIcon.tsx`、`repoEnrichCache.ts` 中散落的 `startsWith('data:')` 判断（确保 Live Demo 与单测的 `data:` 仍完全兼容）；
   - `assetCache.ts` 仅需缓存轻量 `remoteUrl -> localAssetUrl` 映射（大幅收紧字符预算，量化实际 JS 堆变化），并确认 `sanitize.ts` 仍严格禁止 `<a href>` 出现 `yezi-asset:` / `http://yezi-asset.localhost/`。
   - 若已无任何生产调用依赖 `base64` 编解码，可从 `apps/tauri/src-tauri/Cargo.toml` 清理多余直接依赖。

兼容旧 `data:` 输入与 Demo。协议切换前验证各平台 WebView 的 CSP、更新失效和离线显示。路径解析和元数据读取不得阻塞事件泵。

## 实施验收清单

- [x] 单测验证 `CoreEvent::IconReady` 携带 `path` 时，`yezi://icon-ready` 载荷直接含合法协议 `local_url`，前端 `iconStore` 采纳后不再追加发起 `get_or_fetch_icon` IPC。
- [x] 单测验证 `sanitize.test.ts` 确认 `<a href="yezi-asset://...">` 被拒绝，而 `usePatchMarkdownImages` / `AppIcon` 正常渲染 `yezi-asset://`、`http://yezi-asset.localhost/` 与 Demo `data:`。
- [x] `cargo test --locked -p yezi-tauri`、`pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo` 全绿；并在 `## Comments` 记录 `search_apps('')` 响应体字节数对比。
- [ ] Windows WebView2、macOS WKWebView 与 Linux WebKitGTK 按平台验证 CSP、离线显示及真实更新失效后，再开放生产协议切换。

## 边界与交付

不得破坏 `repo_card_cache` 的持久化边界（持久化层仍只存远端 URL，不将本地协议 URL 写回 SQLite 远端字段）。

## Comments

- 发布门禁尚未解除：Linux WebKitGTK、Windows WebView2、macOS WKWebView 的原生 CSP、离线解码及更新失效均未在此环境验证。生产 `VERIFIED_WEBVIEWS` 为空，三平台仍走 38 签收时的 Base64 路径；没有网页、设置、环境变量或 IPC 选项可绕开门禁。MockRuntime 在测试内部选择同一 presenter 的候选路径，不等于启动原生 WebView。动态徽章及不符合协议根的旧缓存仍保留兼容呈现，故直接 Base64 依赖暂不删除。
- 流式事件仍以远端 URL 保持原有优先级、世代和持久化语义，仅在候选模式从有授权的本地缓存路径附 `local_url`。单独的有界投影工作者处理磁盘路径/元数据；遇到顺序屏障或饱和时，已排队的事件按原序送兼容载荷并使稍后投影失效。前端有合格 `local_url` 时直接呈现、无二次 IPC，缺失或无效时维持旧单飞。远端字段及共享富卡不会写入本地协议地址。
- Markdown 仅将后端有效的本地映射写入原 DOM 图片；作者提供的两平台本地 origin 不进 `href`、`img[src]` 或 `srcset`。默认兼容路径的 Base64 仍享有 120 条/48 Mi 字符的原预算，短协议地址使用独立的 120 条/256 Ki 字符 LRU（包含来源键），两池合计另受远端键长度、条数与各池字节上限约束。登录态变化清空两池、拒绝迟到结果且不破坏新会话同键请求；已挂载代理图片只清图片属性，文本不重挂，不宣称删除宿主磁盘或原生 WebView 缓存。
- 三平台最短原生验收：在带正常 Tauri 依赖的各自原生离线测试机上，用 Python 3.12+ 运行 `python tests/fixtures/tauri_asset_native_probe.py --launch`（默认不加 `--launch` 只准备隔离树）。确认 `native-result.json` 中 Linux/macOS 为 `yezi-asset://localhost`、Windows 为 `http://yezi-asset.localhost`，原图实际解码 1×1，同长度替换后 URL 变更且实际解码 2×1，编造版本被拒，外部图像触发 `img-src` 拒绝；随后原生确认真实离线主页/详情/README 和 IconReady 延迟到达无二次调用。保留系统、WebView、架构与结果证据，再单独按目标批准生产切换。当前只验证生成隔离树和构建探针页面，未运行原生探针。
- 同一份官方 366 项目录/配对的 366 张本地 PNG，`1dfa8095` 与候选分别在清空本仓库编译产物后，通过真实 Tauri MockRuntime IPC 捕获序列化响应体。`search_apps('')` 只投影目录元数据，不水合本地图片：旧版、候选默认和协议模式均为 **284,802 B** 且逐字节相同。真实 `get_confirmed_icons_batch` 才返回本地图片：旧版及候选默认 **24,036,319 B**（两者逐字节相同），候选协议 **23,425 B**（减少约 **99.90%**）；对照 Base64 逐条解码与原 PNG 比对。未把其他命令的差值算成空词搜索收益。
- 独立 Chromium 156，每模式 5 个新浏览器、配对交错次序，读入上述真实图标 IPC JSON；用真实前端资产缓存及 Tauri JS SDK 处理 120 条独立模拟宿主回复，释放初始批量响应，CDP 强制 GC 后测 JS 堆增量。旧版 / 候选默认兼容 / 候选协议三组差值（B）：保留 366 个图标响应为 **24,063,188 / 24,063,188 / 50,660**；释放批量响应后缓存留存为 **7,935,808 / 7,950,384 / 85,556**。各组首访 120 次 IPC、保留 120 项，反向或交替重访全部 **0 次追加 IPC**。兼容路径没有协议内存收益，也没有为节省堆牺牲热路径命中；先前只保留 3 项的全局预算已否决。数据是 JS 堆而非解码/GPU/整个进程内存，不是原生 WebView 结论。
- 现有 SQLite 写入口带实际往返断言：Win localhost 形态、同源格式变体与自定义协议都不写进远端字段，原远端地址保留（1/1）。Linux Tauri 完整测试用既有私有真实 dpkg runner，23/23，未跳过。缓存预算/私有失效定向 35/35，在已测 Rust 源未变时仅重验前端。粗筛时旧夹具叠加内置目录成 732 的失败与候选测试签名首轮编译失败均保留，不计入通过结果。
- 原始 IPC、Chromium、Rust/ELF 校验、构建及原生准备日志位于 `.git/049-local/artifacts/s12-39/`。生产默认仍未切换，因此本单保持开放，不据这些结果解锁依赖原生门禁的后续票。
- 最终前端按 5216f0bf（含 18 和 25）加本单冻结：TypeScript 与全部 Vitest 179/179 文件、1943/1943 测试，稳定版及 Demo 构建 exit 0。Rust 的资产源码在缓存修订前后相同，沿用已核验真实 ELF 与已交还的主构建队列。
- 兼容门禁实现提交（不代表原生签收）：`b4c9a318`。
- latest IPC 勘误 `ad832d27`：保留六个平铺请求参数与同一 CoreRuntime；原 8/7 参数严格 lint 保留为负例，修复后 Tauri all-targets strict Clippy 通过。独立基线真实 MockRuntime latest 2/2；22 候选组合 latest 2/2、startup 1/1。成功、真实 SQLite 失败及缺失 Core 都走原生命令注册路径；未运行系统 WebView，不改变 39 的原生签收状态。
