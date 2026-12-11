# Issue 02: 工作区版本对齐 `0.2.7`、对照账本与 `.scratch/README.md` 刷新

Status: resolved
Blocked by: 01, gpui-sync-01/06, gpui-sync-02/03, gpui-sync-03/04, gpui-sync-04/03

## Summary

将 `gpui` 分支工作区版本号从 `0.2.4` 同步至与 `main` 一致的 `0.2.7`（保持 `[app].channel = "preview"`），并将 `.scratch/gpui-migration/parity-ledger.md` 与 `.scratch/README.md` 刷新至 `main` `75eb5895`（`v0.2.7`），完整记录每笔提交的同步/已闭环/N/A 结论。

## Scope

- Allowed to modify:
  - `Cargo.toml`、`Cargo.lock`（通过 `cargo xtask bump 0.2.7` 或精确更新 workspace version）
  - `.scratch/gpui-migration/parity-ledger.md`
  - `.scratch/README.md`
- Do not modify:
  - `config.toml` 中的 `[app].channel`（保持 `"preview"`，切 `stable` 仍由维护者单独决策）

## Implementation Details

1. **版本对齐 `0.2.7`**：
   - 运行 `cargo xtask bump 0.2.7`（核验其更新的文件清单与 `Cargo.lock` 一致性），确认 `[app].channel` 保持 `"preview"`。
2. **刷新 `parity-ledger.md` §7（对标 `b9820787..75eb5895` / `v0.2.7`）**：
   - 将 §7 标题与比对基线更新至 `75eb5895`（`v0.2.7`），逐一登记 `main` 分叉后的全部 13 个提交：
     - `df4630dd` / `9d098a38` / `6d14c8ad`（统一安装与原地更新引擎）→ 已随 `gpui-sync-01` 同步
     - `ccb0e752`（配置与日志目录统一）→ 已随 `44f74c19` 同步
     - `7f7ecd96`（README 缓存、TTL、OAuth 清理与刷新竞态）→ 已随 `gpui-sync-03` 同步
     - `0b8de1d2`（README macOS `.dmg` 说明）→ 已随 `40809b93` 同步
     - `fa279c1c` / `f1840dce`（500KB 门禁、用户配置模板、解锁 `submit_issue_url`、TTL 兜底与测试解耦）→ 已随 `gpui-sync-02` 同步
     - `dae3e38e` / `254bc1c0` / `7616add3`（`recommend/` 抽离、HeroBanner 清理、设置页重选/清空兴趣方向）→ 已随 `gpui-sync-04` 同步
     - `1a17b7e4`（动态徽章 Rust 代理，WebView CSP 为 N/A）→ 已随 `gpui-sync-03` 同步
     - `75eb5895`（clippy & fmt）→ 已随对应 Spec 同步
   - 同步更新 §4 / §5 / §6 中涉及 `HeroBanner`、`AffinityPrivacySection`、`ShareBadgeModal`、`InterestChips`、`get_readme_variants`、`install_app`、`recommend` 的对标 SHA 至 `75eb5895`。
3. **更新 `.scratch/README.md`**：
   - 在目录索引中补充 `gpui-sync-01..05` 同步专题说明，保持无死链。

## Acceptance Criteria

- [x] `Cargo.toml` workspace version 为 `"0.2.7"` 且 `config.toml` `[app].channel` 仍为 `"preview"`；
- [x] `parity-ledger.md` 覆盖至 `75eb5895`（`v0.2.7`）且全表零 `todo` / 未闭环项；
- [x] `cargo check --workspace` 与 `cargo test -p xtask` 全部通过。

## Comments

- 2026-12-11 — Resolved in `gpui-sync-05` governance closure (`v0.2.7` parity with `main` `75eb5895`).
