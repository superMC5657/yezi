# ADR-0018：开源协议门禁可配（`license_gate`）与 D1 默认严格

- 状态：Accepted
- 日期：2026-10-17
- 关联：ADR-0017（本地自维护草稿 overlay）、D1 纯粹开源
- 范围：仅后端（`config/yezi.toml [license_gate]` + `LicenseGateConfig` 解析 +
  提交档门禁判定）；不在 SettingsView 暴露前端开关 UI，门禁静默生效。

## 1. 背景

D1 要求仅收录 OSI 认证开源协议，提交档校验（`SubmitStrict`）默认校验
OSI 全量名单。用户需求希望门禁可配置、可控范围（例如本地实验性收录
非 OSI 条目），但默认必须保持 D1 严格，且关闭行为只影响本地、可审计。

## 2. 决策

1. **门禁默认开启**。`config/yezi.toml` 的 `[license_gate].allowed`
   可以收窄为 `DEFAULT_LICENSE_ALLOWLIST` 的子集。反序列化内置配置时，缺少该段
   或 `allowed` 字段会使用默认名单。`crates/yezi-net/src/config/tests.rs` 中的
   `license_allowed_entries_are_valid_non_empty_osi_tokens` 校验门禁开启时名单非空，
   并逐项检查归一化后的许可名非空且属于默认名单。测试不要求顺序或条目数量相同。
2. **解析**：`config::LicenseGateConfig{enabled, allowed}`，名单匹配两侧均经
   `normalize_license_token` 归一（config 子集大小写/空格形态同样命中）。
   内置 `[compile_locks].locked` 默认锁定 `license_gate`，外部 `config.toml`
   无法覆写该段。构建时显式解锁后，外部覆写遵循
   [ADR-0034](0034-unified-config-layering-and-compile-locks.md) 的合并与校验规则。
3. **生效点**：仅提交档（`mark_submitted` / Issue 预填链接）；
   暂存档（`DraftLenient`）行为不变。门禁关闭放行任意非空 license，但记
   WARN 审计日志（`license gate DISABLED … (local-only bypass, non-official)`，
   口径参照 `fetch_remote_catalog` 非默认源 WARN，仅日志文件可见）。
   前端 `validatePendingDraft` 是 UI 即时镜像（同步内联报错，名单取自本命令只读查询），
   `validate_custom_item` 是唯一权威；两侧由同一份契约样例
   `tests/fixtures/draft-validation-cases.json` 各跑一遍
   （`PendingView.validationParity.test.ts` / `db::custom_apps::tests::draft_validation_matches_shared_parity_cases`），
   新增规则先加样例再实现。协议归一两侧逐字符把空格/下划线折成 `-`（不折叠连续空白），
   连续空格样例已纳入契约集。
4. **关闭只影响本地**：官方生态仓（`yezi-catalog`）仍以 OSI 为准；
   本地放行的条目提交到官方仓后仍走官方 PR 准入校验，不保证合入。

## 3. 为何默认严格且关闭可审计

- 默认开启 + 全量名单维持 D1 严格校验语义；
  显式关闭才会放宽，且每次放行均记录 WARN 日志用于审计与回溯。
- `allowed = ["MIT"]` 将提交范围收窄至 MIT。解锁后若外部覆写开启门禁，
  但名单为空或所有条目归一化后均为空，则整段回退到内置基线并记录启动告警。

## 4. 后果

- 正面：支持本地实验或内源场景按需配置，且不影响官方收录口径。
- 中性：`validate_custom_item` 接收 `gate` 参数执行门禁判定。
- 风险：关闭门禁后提交的非 OSI 条目会在官方生态仓准入检查中被拒绝——WARN 日志明确记录“仅本地生效”。
