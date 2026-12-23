# 核对 Tauri 重新挂载视图时的平台补查次数

Status: needs-triage

## 待验证

`apps/tauri/src/app/hooks/usePlatformBackfill.ts` 和 `apps/tauri/src/services/trends/boardSession.ts` 在各自的视图周期内维护尝试记录。视图重新挂载时可能再次调用 IPC。共享核心的 `platform_failures` 会阻止同一会话中的失败项自动访问 GitHub，额外 IPC 的实际成本尚未量化。

## 后续核对

用一次失败、离开视图、重新进入、手动刷新这组操作，分别统计 IPC 与 GitHub 请求数。只有测得重复 IPC 造成可见开销时再考虑简化调用。保持失败仅临时显示 Other、手动刷新可查、错误结论不落盘的行为。
