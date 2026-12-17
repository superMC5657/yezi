# Issue 28 · 通过稳定产品身份核对 macOS 原位替换

Status: ready-for-agent
Blocked by: 27

[S08 · macOS 应用包、PKG 与独立程序](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-10**。直接前置为 [27](27-mac-import.md)。直接后续为 [37](../../10-native/issues/37-mac-native.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)。

## 目标与复现输入

旧版和新版 Fixture.app 名称及主程序相同，却分别使用 com.example.editor、com.example.other。当前文件逻辑允许替换。

## 生产入口

- `installer/{bundle.rs:280,bundle.rs:451,platform/macos.rs:206,engine.rs:1240}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 staging 内比较原凭据、Bundle Identifier、主程序以及可用的签名发布者连续性。对旧版有可信签名而新版无效或发布者变化的情形提供具体核对结果。
2. 保留身份明确且未签名的正常开源应用。只在身份迁移或真实歧义时要求重新核对，不能仅凭同名授权。
3. 确认同一产品后沿用原路径与用户命名。替换失败复原旧包，恢复失败保留可找到的备份和历史。

## 实施验收清单

- [x] 同名不同 ID 的替换在移动旧件前失败，旧包内容、签名及数据库均不变。
- [x] 覆盖改名同 ID、有效同发布者、发布者不一致、原签名无效、双方未签名及凭据过期。相同产品的正常升级无需重复确认。
- [x] DMG 与应用包压缩文件都经过同一身份核对，替换前竞态不能跨实例生效。

## 边界与交付

只在 macOS 上给出签名验证结论。具体证据链由 37 原生复核。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux 隔离目录走真实 staging/publish：新旧包同名但产品 ID 不同时在移动前拒绝，旧收据及程序字节保持不变；校验主程序和过期凭据，发布时沿用原登记路径并向上层返回同一路径。两种包源共享身份门。macOS 分支另外调用系统 codesign 校验签名及团队连续性；Linux 运行共享身份、暂存和可控复制边界；不编译或调用仅在 macOS 构建的 codesign、hdiutil 系统分支，未验证真实签名、挂载、授权或原生 UI。安装器 bundle 定向 12/12、platform::macos 10/10。本单原生签名验收开放。

- [x] 分项核验：隔离替换拒绝同名不同 bundle ID，旧程序字节和数据库收据保持原样；发布者及签名验证的真实 macOS 行为待验。

- Linux 已对 [同卷实际发布](../../../../../crates/yezi-desktop/src/installer/bundle.rs#L528) 核验同名异 ID 在移动旧件前拒绝，旧文件和凭据保持；另对外部改名同 ID 连续两次发布，独立台账、邻居和原路径均符合（374bcb02）。[原生 codesign 发布者校验](../../../../../crates/yezi-desktop/src/installer/bundle.rs#L391) 不用替身宣称发布者验证；有效 Apple 团队签名、AdHoc、签名丢失/无效、发布者变更、原生 DMG 都要在一次性 macOS 中运行 37。

### 分项证据与目标机复测（不改变上方原始验收项）

- [x] 改名同 ID 的普通无签名应用可直接两次原位换代；阶段中的旧路径凭据已经失效时拒绝。
- [ ] 在 macOS 核验真实有效同发布者、发布者不一致、原签名无效及原生未签名应用。
- [x] 共享归档和隔离 DMG 暂存路径拒绝不匹配的原实例；暂存后路径变化、复制或交换失败不把新的文件组合记为现有实例。
- [ ] 以真实 DMG 挂载和签名复核同一身份判断。

**最终隔离验收。** 公开暂存/发布经过真实目录、原标识、独立台账和代次检查。`staged_bundle_publisher_observations_preserve_original_and_ledger_on_refusal` 仅把 macOS 给出的签名结果作为受控观察：同 Team 或双方无签名允许；异 Team、丢签/无效、响应过期、错 ID 等拒绝时原件、邻居、台账不变。相同可信产品不新增确认。`copied_dmg_layout_checks_framework_before_release_publication` 从复制完成的树进入与归档共用的真实发布入口；两源均在交换前核对原实例。此处只签实施决策与竞态保护；没有在 Linux 对任何 Mac 签名下真实性结论，真 `codesign` / DMG 挂载交 37。
