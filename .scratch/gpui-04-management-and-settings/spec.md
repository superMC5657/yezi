# Feature Spec (Group 4): 管理域视图与设置中心迁移（Management & Settings）

> 状态：Implemented（4 个 Issue 主视图与单测已落地；部分筛选签、角标同步、草稿表单联动与设置页进度/锚点细节待后续复审收口）
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 前置依赖：Group 2（[`.scratch/gpui-02-design-system-and-shell/spec.md`](../gpui-02-design-system-and-shell/spec.md)），其中 `SettingsView` 的客户端自更新行同时依赖 `gpui-01/05`
> 关联契约：`CONTEXT.md`（我的应用、收录页/草稿/本地库/转正、设置中心 6 分组、OAuth Device Flow、主机配额指示器、本地隐私数据看板、自定义扫描路径、Node 全局包、Star 列表快照缓存）、`docs/count-display.md`、`docs/notifications.md`、ADR-0008/0017/0018/0019/0020/0022/0024/0026/0027/0033/0034。
> React 对照源：`git show gpui-baseline:<path>`；`main` 上的后续前端修改按 `parity-ledger.md` 同步。

---

## 1. 范围与视图清单

本组覆盖侧栏「管理（Assets）」分组、「收录页（Pending）」与底部「设置中心（Settings）」共 **4 大重交互视图**：

1. **我的应用（`InstalledView`，`installed`）**：合并展示已安装应用与可用更新（ADR-0022），提供 `全部 / 有更新 / 已锁定 / 已隐藏` 四个筛选签 + 页内实时搜索 + 存量扫描入口 + 流式更新检查进度条 + 在途下载/仅下载任务行 + 版本内联编辑/探测 + 更新日志抽屉 + 批量更新 + 启动/卸载/取消纳管。
2. **收藏与关注（`FavoritesView`，`favorites`）**：三子签 `收藏 (local)` / `关注 (watched)` / `Star 同步 (starred)` + 页内搜索 + 关注新版本提醒面板 `WatchReleasesPanel` + GitHub Star 分页同步与私有快照隔离 + 分享应用合集入口。
3. **收录页（`PendingView`，`pending`）**：四个平级顶层互斥 Tab（`草稿 draft / 待提交 to_submit / 已提交 submitted / 已归档 archived`）+ 智能首次非空落点 + 左侧列表与右侧双栏编辑表单/实时预览卡 + OSI 协议门禁实时校验 + 本地收录 / 退回 / 撤回 / GitHub Issue 预填提交。
4. **设置中心（`SettingsView`，`settings`）**：严格按 ADR-0008 与 `CONTEXT.md` 划分 **6 个规范分组**（外观 / 更新与规则 / 存储与安装 / 网络含 `#settings-account` / 用户画像含 `#settings-affinity` / 数据与备份），并支持从侧栏账号胶囊或精选页锚点直达滚动定位。

---

## 2. 核心业务口径与交互红线

- **资产面零静默网络（ADR-0019）**：「我的应用」与「收藏 / 关注」默认零网络只读本地 SQLite 与缓存，仅用户显式点击「检查更新」「刷新关注」「Star 同步」时才发起网络请求；
- **数量 100% 闭合（`docs/count-display.md` & `.scratch/view-counts-and-filter-consistency`）**：
  - 页内搜索框叠加全局平台筛选后，实时联动页内全部筛选签 / Tab 的 `<CountBadge>` / `<CountLabel>`，保证任何时刻 **「激活 Tab 上的数字 === 下方实际渲染的行/卡片数」**；
  - 侧栏全局角标不受页内临时搜索框影响，只随全局 `selected_platforms` 变化；
  - 磁盘非空但被平台筛空时，保留顶栏并渲染 `FilterEmptyState`（绝不误报「暂未安装任何应用」或「暂无收藏」）。
- **通知选型克制（`docs/notifications.md`）**：
  - 设置项切换（主题/语言/字号/缩放/开关）成功静默生效，只在失败时反馈；
  - 客户端自更新、镜像测速、清单同步、备份导入导出均使用原地 `InlineNotice`（仅当用户离开设置页且长耗时任务落定才由 Toast 兜底）；镜像测速 `>= 400ms` 必须使用 `warning` 语义色而非 `error`。

---

## 3. 实施 Issue 拆分与依赖拓扑

本组 4 个 Issue 均依赖 Group 2 完成，彼此**完全可并行实施**：

```text
                        [Group 2 完成]
       ┌──────────────┬──────────────┬──────────────┐
       ▼              ▼              ▼              ▼
[01 我的应用]   [02 收藏与关注]  [03 收录页]    [04 设置中心 6 组]
                                                    ▲
                                            (依赖 gpui-01/05)
```

1. [`01-installed-view-and-download-manager.md`](./issues/01-installed-view-and-download-manager.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
2. [`02-favorites-watched-and-starred-view.md`](./issues/02-favorites-watched-and-starred-view.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
3. [`03-pending-view-and-draft-editor.md`](./issues/03-pending-view-and-draft-editor.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
4. [`04-settings-view-six-groups.md`](./issues/04-settings-view-six-groups.md)（`ready-for-agent`，`Blocked by: gpui-01/05, gpui-02/06`）

---

## 4. 整体验收标准

- 4 大管理/设置视图全部接入 `MainShellView` 且功能对标 `gpui-baseline` React 实现（弹窗入口以 `OpenModal::*` 指令派发为准，见 Group 3 spec）；
- 原生文件/目录选择一律用 GPUI `cx.prompt_for_paths` / `cx.prompt_for_new_path`，剪贴板用 `cx.write_to_clipboard`；`yezi-core` 只接收结果路径；
- 全部筛选计数、空态分流、下载进度与取消、OAuth 登录设备码流程、自更新检查与下载、草稿提交与数据备份导出/导入均有完整单测与 GPUI headless 验证；
- `cargo test -p yezi-gpui` 与 `cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
