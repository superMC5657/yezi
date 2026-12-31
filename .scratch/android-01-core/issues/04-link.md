# Android 01-04 · 验证 NDK 编译与最终链接

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-03](03-runtime.md)

## 交付

解决目标专属 TLS 与 SQLite 构建问题，在 `crates/yezi-core/examples/android_core_smoke.rs` 增加只调用公共门面的最小链接样例。保持桌面工作区测试可构建。把工具链和可重复命令写入 `docs/guides/` 并在 `docs/README.md` 登记。

## 验收

- [ ] 从干净环境完成目标 check、build 和样例链接，记录 readelf 的机器类型和动态依赖。
- [ ] 样例实际引用启动、搜索、详情、收藏、事件订阅和关闭，链接器不能把这些路径当作未使用代码移除。TLS 证书检查保持启用，无宿主库误链接。

## Comments
