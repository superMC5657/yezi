# Issue 02 · 缓存 README 等 Markdown 的预处理结果

Status: resolved
Priority: P1
Blocked by: 01
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

`MarkdownView` 使用稳定的解析器扩展，但仍在渲染时执行代码围栏分段、提示块替换、链接处理、图片重写和 HTML 扫描。正文、图片状态与样式应能独立更新。

## Scope

涉及 `components/markdown_view.rs`、`modals/app_detail/{mod,readme_section}.rs`、`views/installed/changelog_drawer.rs` 和 `modals/launchpad_discussion/view.rs`。复用本组 Issue 01 的内存资源查询。

## Implementation Details

1. 在内容到达或变体切换时保存共享文本与修订标识，避免每次绘制 `active_md.to_string()` 或为命中判断重新哈希整篇正文。复用既有 `TextView` 和 `CENTERED_MEDIA_EXTENSIONS`。
2. 缓存稳定的文本片段、经校验的链接和图片引用。键包含仓库解析上下文、内容版本、语言与影响图片选择的主题信息。图片加载、失败和过期只更新引用片段或对应资源表，不把带占位的最终字符串永久冻结。
3. 由文档所属视图管理生命周期或使用有限容量。强刷、切换相似开源项目、变体切换和登出时隔离旧内容。关闭文档后释放私有文本、回调与资源引用，不把窗口和 Entity 强引用存入长期全局缓存。

## Acceptance Criteria

- [ ] S3 预热一篇含多图与动态徽章的 README，连续绘制 10 次并依次完成图片加载，额外全文扫描次数为 0，加载占位正确替换。无关进度不破坏选择与滚动。
- [x] 相同正文但不同仓库的相对链接、深浅色 picture、语言提示、代码围栏、居中 HTML、危险协议拦截与原预处理结果一致。
- [ ] 详情原地切换、强刷与旧变体迟到、退出账号后重新进入、更新日志和广场讨论同时显示均不串内容。缓存容量或视图释放有断言。

## Verification

增加跨绘制的预处理计数及内容对照测试。运行 `cargo test -p yezi-gpui markdown_view`、`cargo test -p yezi-gpui app_detail` 和 `cargo test -p yezi-gpui launchpad_discussion`。

## Comments

预热后重绘和逐张送达图片均无新增全文准备。未直接验证拖选范围及日志与讨论叠加显示。见[本轮实测和验证边界](../results.md)。
