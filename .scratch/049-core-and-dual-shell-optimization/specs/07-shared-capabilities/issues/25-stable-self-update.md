# Issue 25 · 独立验证 Tauri 稳定通道自更新迁移

Status: ready-for-agent
Blocked by: 01, 15

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）。没有直接后续。

## 目标与复现输入

Tauri 稳定版与 GPUI 预览版复用核心自更新流程，保持独立发布通道。

## 生产入口

`crates/yezi-desktop/src/self_update/`、`crates/yezi-core/src/services/facades.rs`、`apps/tauri/src/components/ClientUpdateRow.tsx`、`apps/tauri/src-tauri/`、`apps/gpui/src/`、`.github/workflows/release-{tauri,gpui}.yml`。

## 实施范围

1. 对照两套发布清单、签名公钥、版本判定、镜像回退与各平台安装产物。经 Core 门面提供检查、下载、取消及重启，双壳使用同一路径。
2. Tauri 连接命令、进度与 Demo，补齐取消、Linux deb 手动提示、真实重启与错误恢复。保留 `createUpdaterArtifacts: true`。
3. 先验证 stable 产物与签名、升级及失败恢复的兼容性，再移除 `@tauri-apps/plugin-updater`、Rust 注册和废弃权限。环境不足时保留可用旧路径、记录缺项，不关闭工单。

## 实施验收清单

- [ ] 使用固定清单和签名夹具验证 stable/preview 不串线、无更新、无效签名、网络失败、取消、重试与重启。不得用真实发布替代测试。
- [ ] Windows、macOS、Linux 安装流程分别有可复核的隔离验证，含 deb 手动分支。Tauri、GPUI、Web 与 Demo 通过，CI 产物契约保持。

## 边界与交付

独立提交并可单独回退。

## Comments
