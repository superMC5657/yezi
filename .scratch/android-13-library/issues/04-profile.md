# Android 13-04 · 开发者主页和关注作者

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [13-03](./03-star.md)

## 交付

展示头像、简介、可见资料、统计和仓库列表，支持主页链接、项目跳转、查询关注、关注和取消关注。已收录应用与其他公开仓库分开展示，支持搜索、按更新或 Star 排序及切换是否显示 Fork。组织、本人和不支持的来源按实际能力显示。列表截断时明确提示，离线或限流时标识本地目录回退，不能误报为完整远端资料。

桌面行为参照 `get_developer_profile`、`check_github_following`、`follow_github_user`、`unfollow_github_user`。

## 验收

- [ ] 从详情进入作者再打开项目，返回能恢复列表位置、过滤条件及已确认的关系。
- [ ] 作者切换时旧响应不串页。未授权、不可关注、写入失败有明确反馈。

## Comments
