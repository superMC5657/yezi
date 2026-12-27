# 05 · 让应用详情、平台和发布页指向同一条 Release

Status: resolved
Repository: superMC5657/yezi
Blocked by: 04

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

分离 `crates/yezi-catalog/src/github/detail_fetch/` 和 `repositories/detail_service.rs` 中的项目请求与发布请求，经 `yezi-core` 输出两端共用的详情和状态。

- 项目、README、许可证、图标及其 ETag 留在源码仓。Release 请求和预读、写回、304 恢复、轻量平台推导及批量补全使用有效发布仓。检查 `github/repo_batch.rs` 和 `repositories/card_hydrator.rs` 的版本回填，避免源码数据覆盖已选发布记录。
- 扩展必要的 GitHub 响应和详情模型，向双端提供实际发布来源、具体发布页、版本、日期、日志、构建资产及可核对的发布身份。清单快照和实时版本不一致时不能拼接日期。保留应用名称供选包评分。
- 在 `github/http.rs`、`github/release_fetch.rs` 及详情决议处保留足够的错误信息。分仓时禁止依据源码仓成功合成空发布或占位版本。对 latest 404 只在能确认发布仓可读且无符合规则的发布时判空。
- 沿用 `yezi-assets` 的平台、架构与安装能力判断，区分仍在加载、查询失败、无发布、无匹配安装包和仅可下载。部分响应不能当作完整资产列表。

## 验收

- [x] A01、A02、A08。模拟两个仓统计、许可证、tag、发布日期不同。断言请求路径、发布页、日志、资产及平台归属。
- [x] A09–A11。冷启动、缓存、304 和失败重试均返回可区分的状态。可继续访问源码信息。
- [x] A13。旧映射的迟到结果不能写缓存、覆盖新详情或被后续 304 复用。

## Comments

详情区分发布查询失败、可读空列表和当前设备无匹配包。见 A01、A08–A11、A13。 [验收记录](../acceptance.md#执行记录)
