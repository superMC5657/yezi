# ADR-0018：开源协议门禁可配（`license_gate`）与 D1 默认严格

- 状态：Accepted
- 日期：2026-10-17
- 关联：ADR-0017（本地自维护草稿 overlay）、D1 纯粹开源
- 范围：本地收录、收录申请、广场预检和第三方目录。

## 1. 投稿许可范围

客户端与 [yezi-catalog](https://github.com/superMC5657/yezi-catalog/blob/main/scripts/lib/license.mjs) 和
[yezi-launchpad](https://github.com/superMC5657/yezi-launchpad/blob/main/scripts/lib/license.mjs) 的许可清单对齐。
客户端判断能否送审，官方仓库根据上游仓库的证据决定是否接收。

| 范围 | 客户端行为 |
| --- | --- |
| 154 个 OSI 相关标识和 3 个仅有完整名称的条目 | 按名单匹配。完整名称忽略大小写和两端空白，不能用连字符代替内部空格。 |
| CC0-1.0 | 作为额外许可接受，单独列出。 |
| 7 个 No-Claude 特殊标识 | 可送审。广场显示警告，收录 Issue 标明需人工复核。第三方目录与镜像不能凭此直接通过。 |
| 许可缺失、未知、闭源或复合表达式 | 默认阻止提交，仍可保存草稿。 |

No-Claude 规范标识为 `MITNC-1.0`、`APACHE-2.0-NO-CLAUDE`、`GPL-3.0-NO-CLAUDE`、
`GPL-2.0-NO-CLAUDE`、`AGPL-3.0-NO-CLAUDE`、`BSD-NO-CLAUDE`、`NO-CLAUDE`。
`MITNC`、`LicenseRef-MITNC-1.0`、`LicenseRef-No-Claude`、`Apache-2.0-NC`
和 `LicenseRef-Apache-2.0-NC` 归一到对应标识。这些变体不归入 OSI，也不折回基础许可。

收录草稿按目录仓规则补查 GitHub 主许可。原始 SPDX 缺失、为占位值或 LicenseRef 时，
先检查正文的特殊协议与专有声明，再回退到托管源全名。移入已有摘要时，规范化过的特殊标识与完整名称也会触发补查。
普通许可正文不能替代目录仓的上游元数据。读取失败仍可保存草稿。

广场预检通过 ForgeProvider 读取 GitHub 主许可与各平台根目录的许可文件，使用默认分支，
最多 5 页目录、12 个候选文件、每个正文 64 KiB，读取总预算为 15 秒。
仅在根目录接口返回 404 时尝试常见文件名。目录列出的文件缺失、重定向、截断、版本变化和读取异常均阻止本次预检。
托管源标识、主许可标识、各文件声明与正文必须相容。明确拒绝授权或用途限制阻止投稿。
许可缺失且没有其他证据时拒绝。只有元数据、证据不完整、正文未核实、多项许可或 No-Claude 条款时提示人工复核。

标准正文使用 `assets/data/license-texts.json`，与 yezi-launchpad 的 `scripts/lib/license-texts.json` 同步。
匹配完整正文或按行分离标准部分后，仍单独核查附加条款。广场数据仓负责最终审核和恢复上架。

## 2. 决策

1. **门禁默认开启**。`config/yezi.toml` 的 `[license_gate].allowed`
   可以收窄为 `DEFAULT_LICENSE_ALLOWLIST` 的子集。反序列化内置配置时，缺少该段
   或 `allowed` 字段会使用默认名单。`crates/yezi-net/src/config/tests.rs` 中的
   `license_allowed_entries_are_valid_submission_tokens` 校验门禁开启时名单非空，
   并逐项检查归一化后的许可名非空且属于默认名单。测试不要求顺序或条目数量相同。
2. **解析**：`config::LicenseGateConfig{enabled, allowed}`，名单匹配两侧均经
   `normalize_license_token` 归一（config 子集大小写/空格形态同样命中）。
   内置 `[compile_locks].locked` 默认锁定 `license_gate`，外部 `yezi.toml`
   无法覆写该段。构建时显式解锁后，外部覆写遵循
   [ADR-0034](0034-unified-config-layering-and-compile-locks.md) 的合并与校验规则。
3. **生效点**：本地收录与提交档（`mark_submitted` / Issue 预填链接）；
   暂存档（`DraftLenient`）行为不变。门禁关闭放行任意非空 license，但记
   WARN 审计日志（`license gate DISABLED … (local-only bypass, non-official)`，
   口径参照 `fetch_remote_catalog` 非默认源 WARN，仅日志文件可见）。
   Demo 的 `validatePendingDraft` 是离线镜像（同步内联报错，名单取自本命令只读查询），
   `validate_custom_item` 是唯一权威；两侧由同一份契约样例
   `tests/fixtures/draft-validation-cases.json` 各跑一遍
   （`PendingView.validationParity.test.ts` / `db::custom_apps::tests::draft_validation_matches_shared_parity_cases`），
   新增规则先加样例再实现。普通标识在本地草稿校验中逐字符把空格/下划线折成 `-`（不折叠连续空白），
   连续空格样例已纳入契约集。
4. **关闭只影响本地**：官方生态仓仍独立核验许可；
   本地放行的条目提交到官方仓后仍走官方 PR 准入校验，不保证合入。

## 3. 为何默认严格且关闭可审计

- 默认开启 + 全量名单维持 D1 严格校验语义；
  显式关闭才会放宽，且每次放行均记录 WARN 日志用于审计与回溯。
- `allowed = ["MIT"]` 将提交范围收窄至 MIT。解锁后若外部覆写开启门禁，
  但名单为空或所有条目归一化后均为空，则整段回退到内置基线并记录启动告警。

## 4. 后果

- 正面：支持本地实验或内源场景按需配置，且不影响官方收录口径。
- 中性：`validate_custom_item` 接收 `gate` 参数执行门禁判定。
- 风险：关闭门禁后提交的条目仍可能被官方生态仓拒绝——WARN 日志明确记录“仅本地生效”。
