# Feature Spec (Group 5): 弹窗体系、富文本渲染与跨视图交互流（Modals & Rich Flows）

> 状态：Implemented（6 个 Issue 全部弹窗、Markdown 渲染、单实例与 7 路由深链已落地；部分焦点循环、异步调度及 Windows 注册表手测待后续收口）
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 前置依赖：Group 2（[`.scratch/gpui-02-design-system-and-shell/spec.md`](../gpui-02-design-system-and-shell/spec.md)），并向 Group 3 / Group 4 预留回调提供最终实现
> 关联契约：`CONTEXT.md`（应用详情、构建资产、应用内仅下载、便携版应用、SHA-256 完整性校验、存量应用管理、相似开源项目、协议深层链接、广场讨论）、`docs/count-display.md`、`docs/notifications.md`、ADR-0004/0015/0025/0028/0029/0030/0033。
> React 对照源：`git show gpui-baseline:<path>`；`main` 上的后续前端修改按 `parity-ledger.md` 同步。复制操作统一用 `cx.write_to_clipboard`，文件/目录选择统一用 GPUI `prompt_for_paths`。

---

## 1. 范围与弹窗/流程清单

本组完成全部 **9 个业务弹窗 + 1 个安全门禁弹窗 + 原生 Markdown/图片缓存渲染 + 单实例 `yezi://` 7 路由深链编排**：

1. **统一弹窗托管壳（`ModalHost` / `ModalShell`）与安全门禁（`InstallConfirmDialog`）**：
   - 分层 z-order 堆栈（如 `AppDetailModal` 内可再弹出 `ShareBadgeModal` 或 `InstallConfirmDialog`）、半透遮罩点击关闭、`Esc` 逐层关闭、键盘焦点陷阱（弹窗打开时暂停顶栏 `Ctrl/Cmd+K`）；
   - `InstallConfirmDialog` 专司安全红线决策（`docs/notifications.md` 形态 E）：① 外部 `yezi://install/{id}` 强制人工确认；② 缺少官方 SHA-256 `Checksum Manifest` 的未校验资产显式放行确认（带原安装上下文重试）。
2. **应用详情弹窗（`AppDetailModal`）**：
   - 顶栏（含 L1–L5 图标轮换与 `IconLevelBadge`、验证/本地徽标、作者跳转、仓库/主页外链、收藏/关注/GitHub 标星校验/移入收录/分享徽章）；
   - 构建资产与安装控制（OS/Arch 相关性排序、推荐资产标注、一键安装/便携自定义目录/应用内仅下载/取消下载/定位落盘文件）；
   - README Markdown 渲染（基于 `gpui-component` Markdown 组件 + 多语言变体切换 `get_readme_variants` + 插图经 `AssetImageCache` 代理缓存零直连）；
   - 底部零网络「相似开源项目」（`get_similar_apps`）支持弹窗内原地跳转对比。
3. **开发者主页弹窗（`DeveloperProfileModal`）**：
   - 头部档案（`CachedAvatar`、账户角色标记 `user/organization/bot/...`、OAuth 关注/取关、`is_offline_fallback` 降级横幅）；
   - 语言分布条与语言圆点（D4 允许的低饱和 GitHub 语言色映射）；
   - 已收录应用网格 + 其他公开仓库筛选/排序/截断提示（`repos_truncated`），点击直达 `AppDetailModal`。
4. **存量应用导入弹窗（`AppImportModal`）与版本规则管理弹窗（`RulesManagerModal`）**：
   - 多源存量扫描（注册表/Scoop/快捷方式/Desktop/AppImage/macOS App/内置便携/自定义目录/npm/pnpm/yarn/bun）、置信度分档与多来源候选切换、批量纳管（ADR-0028 & ADR-0033）；
   - 规则管理五签（`全部 / 已跳过 / 已锁定 / 已隐藏 / 已忽略关注`），页脚原地 `InlineNotice` 反馈（绝不与全局 Toast 双发）。
5. **广场讨论 / 广场投稿 / 分享徽章 / 应用合集分享与预览弹窗**：
   - `LaunchpadDiscussionModal`（GraphQL 已登录互动 / REST 匿名只读降级、讨论 Markdown + 缓存图片、发表评论/回复、顶帖与 Emoji 反应）；
   - `LaunchpadSubmitModal`（`preflight_launchpad_submission` 预检向导 + 预填 GitHub Issue 跳转）；
   - `ShareBadgeModal`（Markdown / HTML 徽章与 `yezi://` 链接一键复制）；
   - `CollectionShareModal`（合集构建与链接导出）与 `CollectionPreviewModal`（解析 `yezi://collection` 最多 30 款应用，仅预览与显式勾选批量安装，绝不静默自动安装）。
6. **跨进程单实例与 `yezi://` 深链全链路（`DeepLinkRouter`）**：
   - 冷启动 CLI 参数 `get_cli_deep_link` 对标基线；热启动单实例跨进程转发（Windows 命名管道 / Unix Domain Socket，唤起并聚焦已有 GPUI 窗口）与 macOS `on_open_urls` 是**新增能力**（基线 Tauri 版每次深链都会拉起新进程，且未接收 macOS URL 事件），完整分发全部 7 类 `DeepLinkAction`。

---

## 2. 实施 Issue 拆分与依赖拓扑

```text
[01 ModalHost 弹窗托管、焦点陷阱与 InstallConfirmDialog 安全门禁]
                │
       ┌────────┼────────┬────────────────┬────────────────┐
       ▼        ▼        ▼                ▼                ▼
[02 应用详情   [03 开发者  [04 存量导入 &   [05 广场讨论/    [06 单实例 &
 & README]     主页弹窗]   规则管理弹窗]    投稿/徽章/合集]  yezi:// 深链]
```

1. [`01-modal-shell-focus-trap-and-install-confirm-dialog.md`](./issues/01-modal-shell-focus-trap-and-install-confirm-dialog.md)（`ready-for-agent`，`Blocked by: gpui-02/06`）
2. [`02-app-detail-modal-and-readme-markdown.md`](./issues/02-app-detail-modal-and-readme-markdown.md)（`ready-for-agent`，`Blocked by: 01`）
3. [`03-developer-profile-modal.md`](./issues/03-developer-profile-modal.md)（`ready-for-agent`，`Blocked by: 01`）
4. [`04-app-import-and-rules-manager-modals.md`](./issues/04-app-import-and-rules-manager-modals.md)（`ready-for-agent`，`Blocked by: 01`）
5. [`05-launchpad-discussion-submit-and-share-modals.md`](./issues/05-launchpad-discussion-submit-and-share-modals.md)（`ready-for-agent`，`Blocked by: 01`）
6. [`06-deeplink-orchestration-and-single-instance.md`](./issues/06-deeplink-orchestration-and-single-instance.md)（`ready-for-agent`，`Blocked by: 01, 02, 03, 05, gpui-03/02, gpui-03/05, gpui-04/01`）

---

## 3. 整体验收标准

- 9 大业务弹窗与 `InstallConfirmDialog` 均可从对应入口正常呼起（即消费 Group 2–4 派发的 `OpenModal::*` 指令）、嵌套叠加、`Esc`/遮罩关闭且不污染背景滚动与快捷键；
- README 与讨论区 Markdown 渲染清晰美观，所有外链图片经 `yezi-core` 磁盘缓存后以本地路径加载（零 UI 直接联网请求），外链点击统一走 `yezi_core::services::system::open_url` 安全校验；
- 冷启动与热启动传入全部 7 类 `yezi://` 深链均精准落点，且 `install_app` 与 `collection` 绝不绕过人工确认自动安装；
- `cargo test -p yezi-gpui` 与 `cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
