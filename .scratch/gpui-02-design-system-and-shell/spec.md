# Feature Spec (Group 2): GPUI 设计系统、应用壳层与全局状态（`crates/yezi-gpui`）

> 状态：Planned
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 前置依赖：Group 1（[`.scratch/gpui-01-core-decoupling/spec.md`](../gpui-01-core-decoupling/spec.md)）
> 关联契约：`CONTEXT.md`（D4 Linear 去彩单色、D10 统一图标与列表富卡管道、双维目录筛选、品牌图标）、`docs/count-display.md`、`docs/notifications.md`、ADR-0015、ADR-0025（严禁 UI 直连远端图片）、ADR-0027、ADR-0032。
> React 对照源：`git show gpui-baseline:<path>`（见路线图 §3.1）。

---

## 1. 目标与核心原则

构建 `crates/yezi-gpui` 的公共地基：能力验证、Tokio 桥、D4 设计系统、双语 i18n、单色 SVG 资产、本地路径图标管线、全局状态树与主窗口壳层。完成后 Group 3 / 4 / 5 可并行开发。

### 1.1 技术底座

- **依赖钉版**：`gpui-component` 钉到具体版本（或 git rev），`gpui` 使用与之完全相同的版本/rev（以 `gpui-component` 自身 `Cargo.toml` 为准），提交 `Cargo.lock`；dev-dependency 启用 `gpui` 的 `test-support` 特性以使用 `#[gpui::test]` / `TestAppContext` / `VisualTestContext`。
- **能力 Spike 先行**（Issue 01 第 0 步）：输入框 IME、虚拟列表、自定义客户端装饰的缩放与拖拽、`img()` 本地路径、SVG `text_color` 继承、Markdown 图片 URL 改写为本地路径、headless 测试，任一项不可行须在进入 Issue 02 前改方案。
- **Tokio 桥**：`yezi-core` 运行在 Tokio 多线程运行时，GPUI 主线程运行自身执行器；`spawn_core(cx, fut, on_done)` 在 Tokio 池执行 IO，结果回主线程更新 `Entity<T>`。
- **事件分发**：单一监听器消费 `CoreRuntime` 的 10 类 `CoreEvent` 分发到各 Store；`Lagged` 时调用 `resync_snapshot()`。

### 1.2 Linear D4 主题

`theme/palette.rs` 是 `gpui` 分支的色值单一真源，初始值逐项取自 `gpui-baseline:src/styles/tokens.css`：

| Token | Light | Dark | 约束 |
|---|---|---|---|
| Canvas / Panel | `#F7F8F8` / `#FFFFFF` | `#1A1A1E` / `#1A1A1E` | 侧栏与内容区同色，1px hairline 分隔 |
| Card / Flyout | `#FFFFFF` | `#232327` | 卡片、浮层、弹窗表面 |
| Text Primary / Secondary / Tertiary | `#08090A` / `#565A62` / `#8A8F98` | `#EDEDF1` / `#A8A8B0` / `#6E6E77` | 仅 400 / 500 / 600 字重 |
| Borders subtle / default / highlight | `rgba(0,0,0,.06/.10/.18)` | `rgba(255,255,255,.07/.10/.16)` | |
| Primary Button | `#08090A` 底 `#FFFFFF` 字 | `#EDEDF1` 底 `#1A1A1E` 字 | 去彩单色 |
| Semantic | Brand `#5E6AD2`；Success `#16A34A`；Warn `#D97706`；Danger `#DC2626` | Brand `#5E6AD2`；Success `#4CB782`；Warn `#F5A524`；Danger `#EF4444` | 仅限星标/榜单/本地黄标/语言点/告警 |
| Radii | xs 4 / sm,md 6 / lg,xl 8 / pill 9999 | 同左 | |
| Scale | `ui_scale` 100/110/125/150 + `font_size` 三档 | 同左 | 映射 `rem_size` 与字阶 |

### 1.3 本地路径图标与资产（ADR-0015 & ADR-0025）

- `IconStore` 接收 `CoreEvent::IconReady`（载荷为本地路径），按 L1–L5 单调优先级与四路 `IconLane`（search / trend / starred / launchpad）世代门控入库；
- 渲染只接受本地 `PathBuf` 或内置 SVG，绝不向 `img()` 传 `http(s)://`；缺失回退首字母徽章（`AppIcon`）或中性占位（`CachedAvatar`）。

### 1.4 全局状态树与口径一致性（承接 `.scratch/view-counts-and-filter-consistency`）

- 严格区分 `full_catalog_apps`（权威基线，含本地库 overlay，不受顶栏搜索词裁剪）与 `search_local_apps`（仅 `home` 搜索态消费）；
- `PlatformFilterStore`：`selected_platforms: BTreeSet<PlatformId>`（空集合法）、`resolved_other_ids`、视图级 `view_platform_counts` 覆盖槽；选择持久化到 `ui_prefs`；
- ID 比较统一经 `yezi_core::forge::canonical_lookup_id`；
- 基线 `window` CustomEvent（`yezi:custom-apps-changed` 等 8 个）改为强类型 `AppEvent`，由 Store 的 `EventEmitter` 分发。

---

## 2. Issue 拆分与依赖

```text
[01 能力 Spike、GPUI 引导、Tokio 桥与窗口生命周期]
                │
       ┌────────┴────────┐
       ▼                 ▼
[02 D4 主题与缩放]   [03 i18n 与 SVG 资产]
       └────────┬────────┘
                ▼
[04 共享 UI 原语与图标管线]
                │
                ▼
[05 全局 AppStore 与派生选择器]
                │
                ▼
[06 主窗口壳层：标题栏、侧边栏、应用卡片与列表]
```

1. [`01-gpui-app-bootstrap-tokio-and-window-lifecycle.md`](./issues/01-gpui-app-bootstrap-tokio-and-window-lifecycle.md)（`ready-for-agent`，`Blocked by: gpui-01/03, gpui-01/04`）
2. [`02-linear-d4-theme-tokens-and-typography.md`](./issues/02-linear-d4-theme-tokens-and-typography.md)（`ready-for-agent`，`Blocked by: 01`）
3. [`03-i18n-and-vector-icon-assets.md`](./issues/03-i18n-and-vector-icon-assets.md)（`ready-for-agent`，`Blocked by: 01`）
4. [`04-shared-ui-primitives-and-icon-pipeline.md`](./issues/04-shared-ui-primitives-and-icon-pipeline.md)（`ready-for-agent`，`Blocked by: 02, 03`）
5. [`05-global-app-store-and-selectors.md`](./issues/05-global-app-store-and-selectors.md)（`ready-for-agent`，`Blocked by: 01, 04`）
6. [`06-app-shell-titlebar-sidebar-and-cards.md`](./issues/06-app-shell-titlebar-sidebar-and-cards.md)（`ready-for-agent`，`Blocked by: 02, 03, 04, 05`）

---

## 3. 整体验收标准

- `cargo run`（默认成员 `yezi-gpui`，二进制 `yezi`）在 Windows / macOS / Linux 拉起无边框主窗口（默认 `1280×860`，最小 `1120×720`，重启恢复上次逻辑尺寸，支持拖拽、缩放、最大化、最小化）；
- 深浅色 / 跟随系统、`zh-CN` / `en-US`、`ui_scale`、字号即时热切换；
- `CountBadge` / `CountLabel`、`ToastLayer`、`InlineNotice`、`StatusBanner` 满足 `docs/count-display.md` 与 `docs/notifications.md`，并有 Rust 守卫测试替代基线 `countDisplay.test.ts` / `notifications.test.tsx`；
- 侧栏 9 视图导航、6 平台芯片（含「全部」重置）、账号胶囊、`Ctrl/Cmd+K` 搜索框（IME 安全、历史下拉）可交互并驱动 `AppStore`。
