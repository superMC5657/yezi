# 052 · GitHub 源码仓与安装包发布仓分离

**已实施 · 固定响应与双端自动化验收** · [验收用例](acceptance.md) · [实施工单](issues/)

首期覆盖 `superMC5657/yezi` 的共享核心、Tauri、GPUI、收录草稿与投稿，以及 `superMC5657/yezi-catalog` 的清单、Issue 入库与保鲜。Launchpad（含官网广场投稿）、其他托管源、叶子自身更新和包管理器专用版本通道均不在本期范围内。

## 1. 目标与依据

用户从源码项目进入应用详情，可以查看真实发布版本、获取适配当前设备的安装包，安装后继续在原应用下检查更新。维护者只需声明一次发布仓，无需为发布仓再收录一个应用。

以 Cumora 为例，[源码仓的 v0.21.1](https://github.com/yetone/cumora/releases/tag/v0.21.1) 没有上传构建资产，[发布仓的 v0.21.1](https://github.com/yetone/cumora-releases/releases/tag/v0.21.1) 有桌面安装包。两条 Release 的 ID 不同。这个版本恰好同名，不能据此建立跨仓 tag 映射。

[Catalog 的字段表](https://github.com/superMC5657/yezi-catalog/blob/main/scripts/lib/catalog-shared.mjs) 和叶子的 [CatalogItem](../../crates/yezi-model/src/catalog_models.rs)，以可选字段 `release_repo` 约定发布来源。叶子的[详情查询](../../crates/yezi-catalog/src/github/detail_fetch/mod.rs)和[批量更新](../../crates/yezi-catalog/src/repositories/detail_service/updates.rs)共用有效发布仓解析。Catalog 的收录补全和定时保鲜按项目和发布分别取数。

## 2. 两仓数据契约

在 `apps/<owner>/<repo>.json` 和聚合的 `catalog.json` 中，紧随 `repo` 增加可选字符串 `release_repo`。以下为条目节选。

```json
{
  "id": "yetone/cumora",
  "owner": "yetone",
  "repo": "cumora",
  "release_repo": "yetone/cumora-releases"
}
```

- **源码仓**始终为 `owner/repo`。文件路径、去重键和应用 ID 始终来自小写源码坐标。每个条目最多指定一个发布仓。
- **有效发布仓**取 `release_repo`，缺省取源码仓。表单留空或清空时省略字段。显式同仓按同仓处理，坐标比较忽略大小写。旧条目无需补字段。
- 只有受信的官方清单与用户本地收录可以指定独立发布仓。第三方清单声明分仓时拒绝该清单，非权威镜像过滤分仓条目。显式同仓不需要额外信任。
- 只接受 GitHub 的两段式 `owner/repo`。两仓校验口径一致，拒绝非字符串、空值、URL、额外路径、点路径、查询、片段及附带的 tag。非法配置要报错，不能当成缺省。允许跨 owner，审核时核实官方关联。

| 归属 | 用途 |
| --- | --- |
| 源码仓 | 应用身份、源码和反馈入口、README、许可证及准入、图标、主页、简介、Stars、Forks、项目名和用于识别应用的名称 |
| 原应用 ID | 安装记录、扫描匹配、收藏、关注、更新规则、深链、去重、转正和下载任务归属 |
| 有效发布仓 | Release 查询、版本与原始 tag、发布时间、更新日志、具体发布页、构建资产、摘要、校验清单和基于资产的平台推导 |

## 3. 发布查询与安装

1. 共享核心分别解析源码和发布坐标。详情、平台补全、已安装与关注更新、本地收录保鲜，以及 Catalog 的收录和刷新均遵守上表。REST 与 GraphQL 采用相同来源，混合查询仍从源码仓取项目字段。
2. 直接在有效发布仓按现有正式版、预发行版和草稿规则选取 Release。Catalog 的多产品 tag 规则仍按原应用 ID 查找，在发布仓候选中筛选。无需查询源码仓是否有对应 tag，也不新增版本通道或按平台回退旧版本。
3. Catalog 的 `default_version` 与 `released_at` 是同一条 Release 的快照。日期按 UTC 记录。实时详情用所选 Release 的版本、日期、日志和发布页，日期未知时不得拼接其他记录的日期。列表或轻量检查可以只展示版本，不能据此确定有可安装包。
4. 从该 Release 的 `assets` 读取实际下载地址，沿用现有平台、架构、包类型、仅下载、镜像和完整性校验规则。已声明的 `platforms` 仍用于目录筛选。禁止从正文、README、文件名猜链接，禁止将 GitHub 自动生成的源码归档或上传的源码包当安装包。
5. 展示、选包与执行绑定同一发布记录。固定有效发布仓、Release ID、原始 tag，并在选包后核对资产 ID 与既有校验证据。默认安装绑定展示的主资产，一键更新绑定检查时的候选资产。历史记录缺少凭据时需要重新检查。重新解析发现换仓、换版或同名资产被替换时，停止本次操作，刷新并让用户重新确认。显式选包和一键更新均适用。

### 分仓失败语义

| 已知事实 | 双端结果 |
| --- | --- |
| 发布仓不可访问、限流、超时或查询结果不足以确认 | 提示“暂时无法获取发布信息”，可重试。保留源码入口。相同来源的旧数据可标为过期展示，不能据此确认新更新或启动新的自动安装 |
| 已确认发布仓可读且无符合规则的 Release | 提示“暂无可用发布版本”，不合成版本或安装包 |
| 已选定 Release，但无当前系统和架构匹配的安装包 | 展示真实版本和发布页，提示“该版本暂无适用于当前设备的安装包”。保留符合既有规则的其他平台仅下载入口 |

单次 `/releases/latest` 返回 404 不能证明发布仓可读。源码仓成功也不能证明发布仓成功。仅获取到版本、资产分页不完整或请求失败时，不能判定“无匹配包”。以上状态均不自动改查源码仓的 Release。

## 4. 缓存、投稿与兼容

- 持久化覆盖清单快照、SQLite 目录投影、本地收录和草稿。发布相关缓存区分有效发布仓，项目缓存仍按源码仓维护。映射新增、替换、删除或转正导致有效仓变化时，隔离旧详情、ETag、发布证据、更新结果和选包状态。丢弃旧请求的延迟回包，即使两仓 tag 相同。
- 两端草稿支持填写、修改、清空和回读。换仓时只重新推导自动生成的平台，历史草稿中已有的平台按手填值保留。共享核心生成 Issue 预填及可复制的 `payload_json`。审核者能同时看到两仓坐标。源码许可证门禁和已有清单来源的信任边界保持有效，发布仓不能借用源码仓的声誉跳过关联核实。
- **旧投稿兼容建议**。新增条目以清单字段为准。针对已收录条目的更新 Issue，缺字段时保留已审核映射，避免旧客户端误删。需要恢复同仓时，维护者从 `apps/<owner>/<repo>.json` 移除字段。
- Catalog 按源码 ID 编译。发布仓不变时沿用现有动态字段保留规则。变更时不能继承旧仓版本和日期。刷新中某个仓查询失败时，保留该仓上次有效数据，允许另一仓独立刷新。
- 旧客户端会忽略新字段，仍可能查源码仓。建议先让两仓支持新契约并完成联调，再随支持该字段的客户端上线启用分仓条目。真实收录和种子清单同步按既有流程进行。验收使用固定样例，无需先发布真实条目。

## 5. 实施工单

两仓共用本目录编号。01 与 04 可独立开始，详细依赖见各工单。验收以[用例表](acceptance.md)为准。

| 工单 | 实施仓库 | 交付内容 | 前置 |
| --- | --- | --- | --- |
| [01](issues/01-catalog-contract.md) | yezi-catalog | 字段、校验与增量编译 | 无 |
| [02](issues/02-catalog-ingest.md) | yezi-catalog | Issue 补全、更新与关联审核 | 01 |
| [03](issues/03-catalog-refresh.md) | yezi-catalog | 分仓保鲜与部分失败隔离 | 01 |
| [04](issues/04-core-coordinates.md) | yezi | 坐标解析、持久化与缓存隔离 | 无 |
| [05](issues/05-core-detail.md) | yezi | 详情、平台、发布页和失败状态 | 04 |
| [06](issues/06-core-updates.md) | yezi | 已安装、关注更新与本地收录保鲜 | 04 |
| [07](issues/07-core-download.md) | yezi | 下载、安装与更新核对发布记录 | 05、06 |
| [08](issues/08-core-submission.md) | yezi | 草稿校验与 Issue 载荷 | 04、05 |
| [09](issues/09-tauri.md) | yezi | Tauri 详情、更新与收录投稿 | 07、08 |
| [10](issues/10-gpui.md) | yezi | GPUI 详情、更新与收录投稿 | 07、08 |
| [11](issues/11-integration.md) | 两仓 | 端到端验收、旧清单与换仓回归 | 02、03、09、10 |

遵循 [ADR-0009](../../docs/adr/0009-catalog-manifest-repository-decoupling.md)、[ADR-0010](../../docs/adr/0010-canonical-app-identifier.md)、[ADR-0017](../../docs/adr/0017-custom-apps-overlay.md)、[ADR-0035](../../docs/adr/0035-unified-installer-and-inplace-update-engine.md) 和 [ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md)。
