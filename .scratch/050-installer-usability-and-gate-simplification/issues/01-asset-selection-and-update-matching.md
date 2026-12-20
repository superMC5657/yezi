# Issue 01: 选包推荐与自动更新匹配放宽

Status: resolved
Blocked by: none

## 背景与痛点

用户实际截图复现（`T3-Code-0.1.17-x64.exe`）：
- 详情页下方清晰列出匹配当前宿主的构建产物：`T3-Code-0.1.17-x64.exe`（`windows (x86_64) · setup_exe · 417.8 MB`）；
- 但点击更新后，顶栏报红：`该 Release 未提供匹配当前操作系统的安装包资产`。

根因链条：
1. `crates/yezi-desktop/src/installer/download.rs`（`select_download_asset_with_plan`）将 `yezi_assets::rank::same_build_line(&p.asset_name, &a.name)` 作为**前置硬过滤**：
   - 扫描导入的应用 `asset_name = "system_detected"`，在自动更新（`explicit_asset_name == None`）时 `same_build_line("system_detected", "T3-Code-0.1.17-x64.exe")` 恒返回 `false`，把全部候选资产过滤为空集；
   - 上游一旦调整发布包命名风格（例如 `App-Setup-1.0.exe` → `App-1.1-x64.exe`），同样过滤为空集；
   - 随后空集传入 `plan.rs::select_asset_for_plan`，触发 `os_candidates.is_empty()`，抛出误导性的 `"该 Release 未提供匹配当前操作系统的安装包资产"`。
2. `crates/yezi-assets/src/rank.rs`（`choose_ranked`）在两个候选同分，或产品前缀与 `repo` 名不完全相同时直接返回 `None`，导致详情页出现无默认推荐（用户明明看到一个可用的 Windows 包却无法一键安装）。
3. `crates/yezi-desktop/src/installer/plan.rs`（`select_asset_for_plan`）对用户**显式选择**的资产仍然施加更新布局亲和硬拦截（`IncompatibleUpdateFormat`），阻断用户主动从 MSI 切到 Setup EXE、或从便携版切到安装版的合理诉求。

## 修改范围

- `crates/yezi-assets/src/rank.rs`
- `crates/yezi-assets/src/eval_tests.rs`
- `crates/yezi-desktop/src/installer/download.rs`
- `crates/yezi-desktop/src/installer/plan.rs`
- `crates/yezi-desktop/src/installer/plan_tests.rs`

## 实施要求

1. **将 `same_build_line` 降级为排序加分项，取消硬过滤**：
   - 在 `download.rs::select_download_asset_with_plan` 中，不再因 `same_build_line` 为 `false` 而剔除当前 OS/架构兼容资产；
   - 当 `previous.asset_name` 有效（非空且非 `"system_detected"`）且与候选匹配同一构建线/渠道时，在打分中给予明确正向加权（例如优先同构建线与同渠道），不匹配时平滑回退到常规兼容资产排序；
   - 扫描导入应用（`system_import` / `system_detected`）在自动更新时可直接走正常同平台/同布局资产选择。
2. **恢复确定性默认推荐（`yezi-assets/src/rank.rs`）**：
   - 在 `choose_ranked` 中，仅在真正无任何当前 OS/架构兼容资产时返回 `None`；
   - 当存在多个同分候选或仓库包含多个产品前缀时，按确定性次序打破平局：优先匹配 `repo` 名 → 稳定渠道优先于预发布 → 主程序优先于配套组件 → 规范格式档位 → 较短/不含重型后缀的文件名 → 字典序，确保正常 Release 总能给出可用推荐，同时允许用户在抽屉中自由改选。
3. **尊重用户显式选包（`plan.rs`）**：
   - 当 `explicit_asset_name.is_some()` 且资产属于当前操作系统（或 `all`）时，不再因“旧布局是 MSI 而新选了 Setup EXE / 便携版”而直接返回 `IncompatibleUpdateFormat` 硬阻断；
   - 仅保留对真正不可执行跨平台资产（如在 Windows 上点安装 `.dmg`/`.deb`）的拦阻，并引导“仅下载”。
4. **修复误导性报错文案（`plan.rs`）**：
   - 区分“该 Release 确实没有匹配当前操作系统的包”与“有本系统包但与当前更新方式不匹配”，禁止在存在兼容本机 OS 资产的情况下返回 `"该 Release 未提供匹配当前操作系统的安装包资产"`。

## 验收标准

- [x] 复现用例：模拟 `install_method = "system_import"`、`asset_name = "system_detected"` 的 Windows 应用（如 `T3-Code-0.1.17-x64.exe`），执行自动更新选包能直接选中 `T3-Code-0.1.17-x64.exe` 而非报错。
- [x] 上游新版本改名（如 `Foo-Setup-1.0.exe` → `Foo-2.0-x64.exe`）时，自动更新仍能选中兼容包；存在同构建线候选时优先选中同构建线。
- [x] 多同分候选或文件名与仓库名不同时，`select_best_asset_for_repo_and_host` 返回确定性默认推荐而非 `None`。
- [x] 更新时用户在详情页显式选择同平台其他可用安装包格式（如 MSI ↔ Setup EXE），规划器放行并生成对应执行策略。
- [x] 定向测试通过：`cargo test --locked -p yezi-assets --lib`、`cargo test --locked -p yezi-desktop --lib -- installer::plan installer::download`。

## Comments

- `download.rs` 不再以 `same_build_line` 过滤候选；`system_detected` 占位名不作为偏好，有效旧文件名只经 `rank::choose_ranked_preferring` 作为最高排序键。Linux deb 变体筛选仅用于自动更新，显式选包直接生效。
- `rank::choose_ranked` 对任意非空候选给出确定性默认：同构建线 → 仓库名产品 → 稳定渠道 → 主程序 → 分数（宿主/格式档位/重型后缀）→ 较短文件名 → 字典序。`eval_tests` 中原先断言 `None` 的平局改为断言确定结果且与 Release 顺序无关。
- `plan.rs`：显式选择本系统资产不再返回 `IncompatibleUpdateFormat`；只有他系统资产被拒并提示“仅下载”。显式跨族（便携 ↔ 安装器）在规划阶段改为全新安装（`plan.mode = Install`），自动更新跨族仍报格式不匹配。仅在确实无本系统资产时才报“未提供匹配当前操作系统”，架构不符另有文案。
- 回归：`automatic_update_selects_compatible_asset_for_imports_and_renamed_releases`（T3-Code `system_detected`、改名、同构建线优先，Loopback Release 全链路）、`plan_tests` 三条新用例；`system_update_rechecks_console_exe_after_download_before_starting` 的显式分支改为断言独立便携安装、原系统文件不变。Linux 专用 `release_http_keeps_six_installed_layouts_on_their_own_artifact` 已按新契约改写（显式他产品放行），本机 Windows 未执行。
- 本机 Windows：`cargo test --locked --workspace --no-fail-fast` 全绿；`cargo clippy -p yezi-assets -p yezi-desktop -p yezi-core --all-targets -D warnings` 通过。
