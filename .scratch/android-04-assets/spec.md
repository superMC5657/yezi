# Android 04 · APK 选择

[总规格](../android-client/spec.md) · 前置 [03 浏览版](../android-03-catalog/spec.md) · [下一步 05](../android-05-download/spec.md)

## 后续回归

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，由 [09A-02](../android-09a-platform/issues/02-browse.md) 承接。列表只显示适配结论，选择时可查看架构、来源和排除理由。能力不足时不推断文件可安装。

## 实施工单

- [01 · 保留 ABI 和构建资产证据](issues/01-evidence.md)
- [02 · 实现 Android 候选选择](issues/02-ranking.md)
- [03 · 展示适配依据并确认选择](issues/03-selection.md)

**交付目标**　详情页能解释选中了哪个 APK、为什么，以及为什么某些项目没有可选包。本步只产生候选，不发起下载。

## 输入与决策

Kotlin 读取 [Build.SUPPORTED_ABIS](https://developer.android.com/reference/android/os/Build#SUPPORTED_ABIS) 的有序列表和系统版本。核心把设备事实与同一有效发布仓、同一 Release 的完整资产列表配对。沿用 [058 资产匹配](../058-release-asset-matching/spec.md) 里的同版证据，不跨仓或跨版本猜文件。

1. 只接受可独立安装的单 APK 候选。排除 AAB、APKS、XAPK、已知拆分包、校验文件、调试包和同版辅助程序。无法从文件名排除的分包留到 05 查包内容。
2. 有明确 ABI 时按设备报告顺序匹配，显式 universal 可作回退。设备只报 ARM64 时不推断支持 ARM32。设备信息缺失时不自动选架构专用包。
3. [single.rs](../../crates/yezi-assets/src/single.rs) 的旧展示字段可能将没有架构标记的 APK 映射为 ARM64。保留原始证据，未标明架构时标注「待检查」，不得等同于显式 ARM64 或通用包。
4. 同级出现不同发行渠道或包变体时展示选择，不能凭下载量替用户切换渠道。无适配版本只展示来源及原因。无法确认包名映射时可浏览，禁止直接安装。
5. 核心返回候选、依据和不可选原因。选定后绑定 `app_id`、有效发布仓、Release、资产身份、文件名和预期摘要等已有凭据。复用 `SharedReleaseTarget`。刷新换仓或变更资产时旧选择失效。

## 安装所需的包名依据

核心只接受官方目录或内置种子中与项目匹配的 Android 包名，以及用户在本地收录时明确核对的包名。绑定项目、有效发布仓和包名，保留来源。附加源按[目录合并规则](../../crates/yezi-catalog/src/github/catalog_service/sources.rs)清空标识符。仓库名、草稿自动推断、广场描述、文件名和待检查 APK 自报的包名都不能单独授权安装。

无可信映射时可浏览，12 起可仅下载，15 起可经本地收录核对包名后重新选包。换仓、映射变更或冲突时废弃旧确认，更新还须满足 07 的已装签名和版本条件。详情、广场、合集与深链共用该判断。

## 固定回放样例

| 样本 | 预期 |
| --- | --- |
| LocalSend 多 ABI 同版，设备只支持 ARM64 | 选 ARM64，排除 ARM32 与 x64 |
| x86_64 设备，只有 ARM64 与显式 universal | 选 universal |
| 只有无架构标记的单 APK | 展示待检查，不把旧展示字段当确认依据 |
| 只有 AAB、拆分包或 Windows 安装包 | 无可选 APK |
| 两个相同 ABI 的不同渠道包 | 解释差异并要求选择 |
| 仅有推导出的草稿标识或附加源声明 | 不授予安装资格，提示缺少确认的包名 |
| 设备信息读取失败或换仓后旧请求迟到 | 不自动选专用包，不恢复旧选择 |

## 验收

- [x] 核心测试用固定数据回放上表。在线详情与旧缓存对同一原始证据给出相同结果，缺少证据时保守处理。
- [ ] 真机与模拟器分别验证 ABI 顺序、候选解释、切换项目和刷新。只有候选选择动作，无下载、安装或权限请求。
- [x] 同批资产在 Windows、macOS、Linux 的既有推荐与仅下载行为无回归。新增 Android 判断不得改变桌面安装资格。
