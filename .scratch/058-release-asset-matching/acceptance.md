# 058 · 真实样本与回放验收

[收录清单](https://github.com/superMC5657/yezi-catalog/blob/7c49450e033dcf9733cffe683e34a33dedc9949c/catalog.json) 共 434 项。2026-12-27 采集到 420 条最新稳定 Release，其中 411 条含文件，共 7,655 个资产。14 个仓库没有稳定 Release，9 条稳定 Release 没有上传文件。另收录一条[用户反馈样本](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2)，含 23 个文件。

基于 `070d363e` 的原始回放结果含 5,059 个展示文件及 1,785 个非空推荐，均包含反馈样本。每条记录评估六种宿主，空推荐也纳入比较。结果为匹配器行为快照，不代表实机安装成功率。

## 离线对照

基线提交为 `8c74ff0f`。样本固定为 435 组、7,678 个文件、2,610 个宿主组合。在同一份输入上，77 组至少一项判定变化。完整结果与操作说明见[回放指南](../../docs/guides/release-asset-matching.md)。

| 文件变化 | 数量 | 核对依据 |
| --- | ---: | --- |
| 排除 | 79 | 62 个符号包，以及 17 个非桌面目标或不满足桌面 tar 条件的文件 |
| 纳入 | 5 | 有明确架构的 AppImage tar 归档 |
| Windows EXE 形态 | 11 | Podman Desktop 6 个，Argus 2 个，draw.io、Joplin 和 MQTT Explorer 各 1 个 |
| 平台 | 35 | 包括平台与架构连写、发行版、MinGW、版本化 macOS 和 ZIP 配对，含同时改变架构的情况 |
| 仅架构 | 68 | 包括 Apple Silicon、Intel 与 Windows 安装器标记前后连写的架构 |

| 默认推荐 | Windows | macOS | Linux | 合计 |
| --- | ---: | ---: | ---: | ---: |
| 改选文件 | 23 | 20 | 3 | 46 |
| 撤下推荐 | 7 | 0 | 10 | 17 |
| 新增推荐 | 0 | 4 | 1 | 5 |

合计展示 4,985 个文件，1,773 个宿主组合有推荐。推荐变化不逐项等同于纠错。变更复核时可以在 PowerShell 中重建基线差异，使用 Python 直接保留 Git 输出的 UTF-8 字节。

```powershell
cargo test --locked -p yezi-assets --lib write_release_decisions -- --ignored
python -c "import pathlib,subprocess; pathlib.Path('target/baseline.jsonl').write_bytes(subprocess.check_output(['git','show','8c74ff0f:tests/fixtures/release-decisions.jsonl']))"
python scripts/diff-release-decisions.py target/baseline.jsonl target/release-decisions.jsonl
```

## 重点样本

- draw.io v33.0.9 的 ARM64 单文件更新选择 `-no-installer.exe`，系统安装使用 `-installer.exe`。
- Patchy v1.62 的 `PatchyWindowsArm64Installer.exe` 与 `PatchyWindowsArm64NoInstaller.zip` 均属于 ARM64，Windows ARM64 默认推荐前者。
- PixiEditor 2.1.2.5 的 `setup64-win.zip` 与同版 x64 安装器和 ZIP 均按 x86_64 判定。在未确认 x64 模拟能力的 Windows ARM64 宿主上不推荐，已确认支持时优先选择 x64 安装器。
- [Argus v0.9.2](https://github.com/Ray-lea/Argus/releases/tag/v0.9.2) 的 x64 和 ARM64 均提供安装器和单文件便携版应用。系统安装与便携更新按原形态选包，静态 PE 安装器特征仍有最终裁决权。
- [Joplin 安装说明](https://joplinapp.org/download/) 确认 `JoplinPortable.exe` 是便携版。[scrcpy Windows 下载说明](https://github.com/Genymobile/scrcpy/blob/v5.2/doc/windows.md) 将 `winarm64` 指定为 Windows ARM64。
- Podman Desktop、Jitsi、Zulip 共 6 个 ZIP 同时有同名 Windows 和 macOS 产物。去除更新清单后的回读仍与全量输入一致。
- Codex 主程序与 `windows-sandbox-setup` 同版发布。辅助程序不能因名称含安装标记获得主程序优先级。Veloren 的 nightly 发布包含 999 个文件，在相同宿主和评分下按完整时间戳选取较新构建。
- 两项推荐的文件仍缺少明确平台标记，分别是 macOS x64 的 `Mailspring.zip` 和 Linux ARM64 的 `pegasus-fe_alpha16-82-gc3462e68_x11-static.zip`。它们沿用通用候选回退，不能由本次回放确认二进制兼容性。

## 自动化验收

Windows 本地运行。Rust 工作区测试 2,599 项通过，17 项忽略。前端检查 2,383 项通过，1 项跳过，生产构建通过。采集和差异脚本 4 项通过。显式生成的候选快照与预期一致。

旧缓存回放使用 `8c74ff0f` 的展示结果、样本中的完整文件清单和模拟的附件标识及 ETag，在内存数据库中读取。435 组文件分类和 2,610 个宿主组合的推荐与当前完整回放一致。另有回归测试覆盖原始正文缺失、附件标识和大小冲突、独立校验清单及 HTTP 304。

采集和回放只读取元数据，未下载样本二进制，也未在 macOS 或 Linux 实机安装。测试覆盖的是文件判定、推荐、缓存与安装规划。
