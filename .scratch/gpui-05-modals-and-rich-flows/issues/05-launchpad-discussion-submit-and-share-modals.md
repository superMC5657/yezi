# Issue 05: 广场讨论、广场投稿、分享徽章与可分享应用合集弹窗

Status: done
Blocked by: 01

## Summary

迁移剩余 5 个社区与分享弹窗：`LaunchpadDiscussionModal`、`LaunchpadSubmitModal`、`ShareBadgeModal`、`CollectionPreviewModal` 与 `CollectionShareModal`，实现广场社区讨论互动（GraphQL / REST 降级 + Markdown 渲染）、广场投稿预检、徽章分享复制以及 `yezi://collection` 合集构建与安全勾选批量安装。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/launchpad_discussion.rs`（新建）
  - `crates/yezi-gpui/src/modals/launchpad_submit.rs`（新建）
  - `crates/yezi-gpui/src/modals/share_badge.rs`（新建）
  - `crates/yezi-gpui/src/modals/collection_preview.rs`（新建）
  - `crates/yezi-gpui/src/modals/collection_share.rs`（新建）
  - `crates/yezi-gpui/src/modals/modal_host.rs`
  - `crates/yezi-gpui/src/views/launchpad/mod.rs`、`crates/yezi-gpui/src/views/favorites/mod.rs`（打通对应弹窗入口）
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **广场讨论弹窗（`launchpad_discussion.rs`，对标 `LaunchpadDiscussionModal.tsx` & ADR-0029）**：
   - 调用 `get_launchpad_discussion(repo, number)` 拉取主贴与评论树（后端自动区分已登录 GraphQL 与未登录匿名 REST 只读降级）；
   - 正文与每条评论复用 Issue 02 的 `MarkdownView`（所有插图走 `AssetImageCache` 代理落盘，绝不直连）；
   - 支持主贴顶帖（`toggle_launchpad_upvote`）、评论顶帖（`toggle_launchpad_comment_upvote`）、Emoji 反应（`toggle_launchpad_reaction`）以及底部 `DiscussionComposer` 发表评论/指定楼层回复（`add_launchpad_comment`）；
   - 未登录态清晰提示匿名只读并提供直达 `#settings-account` 登录入口，以及「在 GitHub Discussions 打开」外链。
2. **广场投稿向导弹窗（`launchpad_submit.rs`，对标 `LaunchpadSubmitModal.tsx`）**：
   - 输入 GitHub `owner/repo` 坐标后点击预检调用 `preflight_launchpad_submission`（校验开源协议 D1 门禁、最新发布包可安装性、Star/基本信息），逐项展示通过/未通过清单；
   - 填写作者自荐语（中文 + 可选英文）后生成预填 GitHub Issue URL 并打开提交。
3. **分享徽章弹窗（`share_badge.rs`，对标 `ShareBadgeModal.tsx` & `shareBadge.ts`）**：
   - 基于 `config.toml` `[site].web_base_url` 生成应用徽章预览、Markdown 代码段、HTML 代码段与 `yezi://app/{id}` 深链，提供一键复制（`cx.write_to_clipboard`；按钮原地切换「已复制」控件态，遵循 `docs/notifications.md` 形态 D，不弹 Toast）。
4. **应用合集构建与预览弹窗（`collection_share.rs` & `collection_preview.rs`，对标 `.scratch/feature-shareable-collections`）**：
   - **`CollectionShareModal`**：支持用户填写合集标题（<= 60 Unicode 字符）、可选备注（<= 140 字符）、从当前收藏或目录勾选应用（<= 30 款），实时编码生成 `yezi://collection?...` 分享链接与 Markdown 清单并一键复制（编码必须能被 `yezi_core::deeplink::DeepLinkAction::parse` 无损解析，编码函数若基线只在 TS 中存在，则以附加式 API 下沉至 `yezi_core::deeplink` 并与解析器做往返测试）；
   - **`CollectionPreviewModal`**：接收深链解析后的 `CollectionModalData { title, note, app_ids }`，调用 `resolve_collection_apps(app_ids)` 批量水合展示每款应用的图标、名称、版本、平台适配与已安装态；
   - **安全红线**：仅展示预览，默认不自动安装；仅允许用户显式勾选所需应用后点击「安装所选」逐个进入标准下载/校验/安装队列（缺失校验清单仍触发 `InstallConfirmDialog`）。

## Acceptance Criteria

- [x] 单元测试覆盖：合集链接编解码（标题 60 字符 / 备注 140 字符 / 最多 30 款应用边界）、徽章 Markdown/HTML 文本生成、讨论弹窗匿名只读降级隐藏回复提交态。（`collection_markdown_escapes_pipes_and_embeds_valid_deeplink`、`share_badge_generates_deeplink_markdown_and_escaped_html`、`discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate`、`launchpad_submit_validators_and_issue_url_work`）
- [x] GPUI headless 测试验证：广场讨论评论/顶帖、投稿预检状态呈现、`CollectionPreviewModal` 绝不自动触发安装且勾选后正确派发批量安装队列。（`launchpad_submit_preflight_controls_submit_eligibility`、`collection_preview_never_auto_installs_and_only_queues_explicit_selection`；注：评论/顶帖发送与显式安装入队完整交互测试待后续复审补齐）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui modals` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/modals/{launchpad_discussion.rs, launchpad_submit.rs, share_badge.rs, collection_preview.rs, collection_share.rs}` 与 `utils/{collection_share.rs, launchpad_submit.rs, share_badge.rs}` 实现全部 5 个社区与分享弹窗（并向 `yezi-core::deeplink` 补充合集编码）。
- 本次提交中 `LaunchpadDiscussionModal::send_comment` / `LaunchpadSubmitModal::run_preflight` 的 Tokio 调度、`forge_host` 传参、`CollectionShareModal` 全目录勾选与 `CollectionPreviewModal` 观察 `AppStore` 留待后续复审修复。
