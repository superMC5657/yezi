# Release 构建资产匹配与样本回放

## 从文件名到安装计划

共享入口是 [`yezi_assets::analyze_release`](../../crates/yezi-assets/src/lib.rs)。输入是一条有效发布仓 Release 的完整文件列表。应用身份及推荐时使用的仓库名仍取源码仓。不要把不同版本或不同仓库的文件合并推断。

| 步骤 | 依据 | 决策 |
| --- | --- | --- |
| [单文件解析](../../crates/yezi-assets/src/single.rs) | 先剥离复合后缀，再按扩展名、平台词和架构词判定 | 区分可安装、仅下载、待确认的 tar 包和排除项 |
| [EXE 角色](../../crates/yezi-assets/src/exe.rs) | 排除独立的卸载标记，将 `no-installer` 识别为便携标记。安装器角色、架构和产品名共用后缀规则 | 明确安装器、明确便携、未标注。未标注的单个 EXE 暂按安装器处理 |
| [同版证据](../../crates/yezi-assets/src/context.rs) | 同名原生包、更新清单、同族 Unix 单文件、显式归档平台 | 只调整弱平台、待确认 tar 和未标注 EXE，最后在同平台同形态组内补全架构 |
| [宿主选择](../../crates/yezi-assets/src/rank.rs) | 操作系统和可用架构、已装构建、产品名、渠道、辅助程序角色、格式及同分规则 | 一项默认推荐或无匹配。更新还受安装布局约束 |
| [安装规划](../../crates/yezi-desktop/src/installer/plan.rs) | 用户选择、原布局、校验后的 PE 特征 | 确定是否启动安装向导或部署单文件，保留原有安装权限和目录确认 |

例如 `Tool-2.0-setup-arm64.exe` 和 `Setup-Tool-2.0-arm64.exe` 均可以佐证 `Tool-2.0-arm64.exe`。配对时只移除独立的安装器标记和一个分隔符，保留产品、版本、架构、变体及其余分隔符。`ToolSetup.exe` 可以判定自身用途，但不能单凭连写后缀认定 `Tool.exe` 是便携版。

原生格式和显式平台优先。ZIP 和 tar 使用不同的平台先验。同名原生包比去掉架构和版本后的模板更有辨识力。详情过滤更新清单后，未标注平台的 ZIP 可用自身缓存的 macOS 判定补回更新清单的分值。此证据只对该文件生效。缓存中的旧 EXE 类型不作为配对证据。

GitHub 详情在本地保存的原始 Release 可用于重新判定 ZIP、恢复被过滤的 tar 归档。发布仓、版本、Release ID、全部附件标识、完整详情的 ETag 和已有附件信息必须一致。缺少原始正文，或新增文件需要从独立校验清单确认时，保留当前可验证的文件，等待发布重验。

## 离线验收

从仓库根目录执行。普通测试不访问 GitHub，不下载或执行任何样本。

```powershell
python -B scripts/test-release-corpus.py
cargo test --locked -p yezi-assets --lib
cargo test --locked -p yezi-desktop --lib paired_windows_gui_exes
```

[原始样本](../../tests/fixtures/release-corpus.json) 包含清单提交、采集日期、应用 ID、实际发布仓、tag、发布时间及文件名和字节数。无稳定版记为 `no_stable_release`，有稳定版但无附件时保留空数组。反馈样本独立存放。文件名按字典序排列，便于审查。

[决策快照](../../tests/fixtures/release-decisions.jsonl) 每行依次为应用 ID、tag、展示文件及六种宿主的推荐。文件值采用 `平台/架构/类型`，没有出现的原始文件表示过滤。未列出的宿主没有可推荐安装包。回放使用默认体积门禁，矩阵覆盖 Windows、macOS、Linux 的 x86_64 和 aarch64，关闭 CPU 模拟和本机 libc 偏好。测试还验证逆序输入、缓存回读及平台推导。产品运行时继续使用实际宿主能力。

## 刷新样本和审查变更

需要 Python 3、Git 和已登录的 GitHub CLI。采集器读取指定收录库 Git 工作区的 HEAD 提交，按 `release_repo` 或默认的源码仓查询 GitHub 公开稳定版，分页时固定首次取得的 Release。网络异常、私有仓、重复文件或总数不符会阻止替换样本。中断后可以用 `--resume` 复用当前清单提交下已经完成的批次。更新全部发布时省略该选项。

```powershell
python scripts/collect-release-corpus.py Z:\web_workplace\yezi-catalog
cargo test --locked -p yezi-assets --lib write_release_decisions -- --ignored
python scripts/diff-release-decisions.py
```

只修改规则时跳过第一条命令，确保比较双方使用相同样本。差异报告逐项列出类别、应用、tag、文件或宿主、原值和新值。`sample` 表示样本增减，`file` 表示去留或分类变化，`pick` 表示推荐变化。快照记录既有行为，不能当作正确答案。先按上游安装说明和同版文件核对差异，再为关键规则补充独立测试。

确认后更新预期结果并重跑离线验收。

```powershell
Copy-Item target/release-decisions.jsonl tests/fixtures/release-decisions.jsonl
cargo test --locked -p yezi-assets --lib
```
