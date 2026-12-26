# 11 · 两仓联调与双端回归验收

Status: ready-for-agent
Repository: superMC5657/yezi + superMC5657/yezi-catalog
Blocked by: 02, 03, 09, 10

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

按[验收用例](../acceptance.md)核对两仓交付结果。使用临时测试清单和固定的 GitHub 响应，避免联网发布或依赖实时 latest。

1. 从 Tauri 和 GPUI 各取一份分仓草稿的 Issue 载荷，交给 Catalog 的收录流程。核对 `apps/yetone/cumora.json`、聚合条目、刷新结果和重复编译结果。
2. 将上述清单交给叶子同步，检查首次导入、重启恢复、详情、平台推导、仅下载、安装、已安装与关注更新。以旧版已安装为起点，核对最后写回的应用 ID 和版本。
3. 用 RustDesk 跑同仓对照，再模拟两仓 tag 不一致、发布仓不可用、无适配包、迟到回包、映射撤销和同名文件替换。
4. 在两仓各自环境验证。Catalog 运行 `node --test` 和 `node scripts/build-catalog.mjs --check`。叶子运行受影响 crate 的测试、双壳边界测试和 `pnpm check`。测试数据及验证命令遵循各仓现有约定。
5. 记录每个用例的输入、预期、结果与证据，区分自动化、真机和未执行项。列明旧客户端忽略字段的影响，以及先支持客户端、再启用分仓数据的上线顺序。

## 验收

- [ ] A01–A15 逐项有结果。两端对相同输入选择同一条 Release，实际传输地址和记录归属正确。
- [ ] 清单往返无字段丢失，原应用身份、安装记录、用户规则及同仓行为无回归。失败场景无静默跨仓下载。
- [ ] 未用真实投稿或正式上架替代测试。Launchpad、官网广场投稿、客户端自更新和其他托管源没有引入本期行为变化。

## Comments
