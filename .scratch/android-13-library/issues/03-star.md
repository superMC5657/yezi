# Android 13-03 · GitHub Star 列表与仓库操作

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [13-02](./02-watch.md)

## 交付

接入 Star 快照、分页、手动刷新、单仓状态核实和 Star 或取消 Star。未登录可指定用户名查询公开 Star，留空提示输入。登录后留空或输入本人用户名（忽略大小写）查本人，指定其他用户查其公开列表。列表查询对象与当前操作账号分开，Star 写入只代表登录账号。

桌面行为参照 `list_github_starred`、`get_starred_feed_cache`、`save_starred_feed_cache`、`repository_star`、`star_app`、`unstar_app`、`fetch_starred_status`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 查看他人 Star 时列表归属与执行操作的账号清晰可辨。操作中只锁定对应行，失败允许原位重试。
- [ ] 用无原生包桥的会话验证公开查询与账号写入，切换平台不改变操作账号。
- [ ] 验证单仓状态失败、限流及连续切换，按钮、计数和列表一致。
- [ ] 进入页面只读快照。切换目标时按缓存新鲜度决定是否刷新首页，旧目标的迟到分页不串入新列表，注销清除私有快照。
- [ ] 一键收藏只处理当前筛选下已加载、已收录且未收藏的项目，分开报告成功与失败。重试不反转已有收藏，不替目标用户执行 GitHub 写操作。

## Comments
