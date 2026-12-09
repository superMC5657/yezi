# Issue 18: Manual Cross-Platform Benchmarks, Installer Smoke & CI Drills

Status: ready-for-human
Batch: Batch 9 (Final Verification & Docs Sync — 人工真机验收单，与 `17` 无文件冲突)
Severity: High (G6-a1, G6-a2)
Exclusive Files:
- `.scratch/gpui-migration/map.md`（§6 实测基准表与覆盖矩阵签收）
- `.scratch/gpui-06-packaging-cutover-and-verification/issues/01-native-bundling-windows-macos-linux.md`
- `.scratch/gpui-06-packaging-cutover-and-verification/issues/02-ci-cd-and-release-pipeline-migration.md`

## Findings

1. **`gpui-06` Issue 04 标为 `done` 且 AC 4 勾选 `[x]`，但 `map.md` §6 缺失 4 项必录实测数据**（G6-a1）
   - `.scratch/gpui-migration/map.md:103-114` 仅有 Windows 体积/冷启/RSS（其中 RSS `91.82–126.17 MiB` 超出 `<= 80 MB` 目标 `+11.82~46.17 MiB`），缺失：
     1. 同机 Tauri `v0.2.4` 基准对比；
     2. 400 行列表与精选网格滚动帧率；
     3. macOS / Linux 实测数据；
     4. 覆盖矩阵逐项冒烟签收结果。
2. **`gpui-06` Issue 01 与 Issue 02 标为 `Status: done`，但各自一半验收条件仍未勾选 `[ ]`**（G6-a2）
   - `issues/01-native-bundling-windows-macos-linux.md:3, 37-38`（2/5 未勾：Windows / macOS / Linux 三平台实装卸载验证，含 `preview` 不改写稳定版注册表验证）。
   - `issues/02-ci-cd-and-release-pipeline-migration.md:3, 36-37`（2/4 未勾：`actionlint` 校验与 `workflow_dispatch` 实操演练）。

## Acceptance Criteria

- [ ] 在 Windows / macOS / Linux 真机补充 `map.md` §6 全部缺失基准（含同机 `v0.2.4` 对比、400 行滚动帧率、RSS 超标定位/结论与覆盖矩阵冒烟签收）。
- [ ] 完成三平台原生安装包实装、升级与卸载验证（含 Windows `preview` 不破坏 `stable` 数据与注册表实测），更新 `gpui-06` Issue 01 状态与 `## Comments`。
- [ ] 运行 `actionlint` 并完成一次受控 `workflow_dispatch` 发布演练，更新 `gpui-06` Issue 02 状态与 `## Comments`。

## Comments
