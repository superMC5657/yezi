# Android 12 · 完整详情、README 与构建资产

[总规格](../android-client/spec.md) · 前置 [11](../android-11-discovery/spec.md) · [下一步 13](../android-13-library/spec.md)

**交付目标**　用户能阅读项目文档、切换同版构建资产、对比相似项目，并区分可安装和仅下载的文件。

## 用户路径与行为约定

从任一列表进入同一详情。聚合项目、开发者、托管源、发布仓、协议、统计、收录徽标、主页、版本说明、README、构建资产及相似推荐。项目切换保留返回顺序，关联账号动作由 13 实现，分享由 19 实现。

详情和列表共用缓存、图标及可用动作。非 Android 文件、分包和暂不支持安装的格式仍可查看及按桌面下载策略导出。仅下载不建立已装记录。18 接入完整后台队列，导出与安装引用不同权限。

## 实施工单

- [01 · 详情元数据、图标和相似推荐](issues/01-metadata.md)
- [02 · README 多语言和资源渲染](issues/02-readme.md)
- [03 · 版本、资产与仅下载](issues/03-files.md)

## 跨端验收

在慢网下从相似项目进入另一详情再返回，切换 README 语言和同一 Release 的不同资产，确认来源、图标、正文、资产与动作始终属于同一个项目。

[components/AppDetailModal](../../apps/tauri/src/components/AppDetailModal) · [modals/app_detail](../../apps/gpui/src/modals/app_detail) · [services/catalog_detail.rs](../../crates/yezi-core/src/services/catalog_detail.rs) · [adr/0030-similar-apps-and-alternatives-search.md](../../docs/adr/0030-similar-apps-and-alternatives-search.md)
