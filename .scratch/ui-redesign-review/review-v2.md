# ui-redesign 最终代码复审

基线 `main` 与合并基点均为 `4344e744`，审查端点 `ui-redesign` 为 `6ca70e00`（含末次链接修复）。自有代码使用 `git diff main...ui-redesign -- . ':(exclude)apps/gpui/vendor'`，450 个文件。第三方只看 `git diff 28534a99 ui-redesign -- apps/gpui/vendor`，6 个文件。提交日志只用来解释意图，冲突时以较晚的说明为准。行号指向审查端点，除非另注。

## 结论

**建议暂缓合并。** 最终版本确认 38 项问题或测试缺口，含高风险 4 项、中风险 26 项、低风险 8 项。数字包括仍能触发的既有问题，不表示全部由修复提交引入。按用户影响排序，优先处理以下四项。

| 优先项 | 实际影响 | 关键位置 |
|---|---|---|
| R05 · 旧安装凭据与现有清单冲突 | 在库一确认卸载 A，实测删除了库二的 B 主程序和 B 专属 DLL | `crates/yezi-desktop/src/installer/protected.rs:142-164` |
| R32 · 共享设置在扫描后变化 | 实测未绑定单文件即替换共享程序并把额外 DLL 写入旧共享目录 | `crates/yezi-core/src/services/scanner.rs:511-516,560-568` |
| R06 · 包中安装器被过滤后误选辅助程序 | 实测原程序被 helper 内容替换，更新仍登记成功 | `crates/yezi-desktop/src/installer/single_file/program.rs:101-120` |
| R31 · 自动补全的最后写入窗口 | 在最后一次核验和替换之间插入一次编辑器保存，实测新值丢失 | `crates/yezi-net/src/config/template.rs:446-463` |

旧报告的 35 项中，18 项按原例已修归类，17 项在相同保护目标下仍有遗漏。遗漏包括原步骤已被拦截、换入口或改变时序仍可触发的情形。详见文末逐项表。

本报告使用 R 编号定位本次发现，F 编号引用旧报告。R 编号按调查记录顺序排列。省略目录的文件与同条上一处同模块路径相对，GPUI 文件相对 `apps/gpui/src/`，Tauri 前端文件相对 `apps/tauri/src/`，安装器文件相对 `crates/yezi-desktop/src/installer/`。测试及未验证边界列在最后。

## 第一阶段 · 独立审查

先按最终差异和 ADR 梳理范围。在这一步封存独立发现后才阅读上一份报告。检查以实际落盘、数据库状态和可达操作为准。高风险指可能损失文件、配置或管理权等，中风险指可重复的功能错误或显著恢复成本，低风险指影响局限且可规避。静态确认、隔离复现与待验证推断分开标注。

### 功能地图

- 安装、更新和卸载，从两端选择位置、预览与排队，到归属判定、程序识别、发布、回滚、清理、历史、备份与旧版记录恢复。含原生包、便携目录、共享单文件、macOS 包和 Node。
- 本地扫描、共享目录、链接、自行更新，从设置与路径规范化到匹配、持久化、更新检查、锁定、启动及操作限制。
- 配置与数据，从旧模板、补全、锁定与布局取值到设置存取、导入导出、数据库及草稿状态。
- 两端页面与交互，覆盖发现、精选与分类、星标、搜索、广场、我的应用、设置、收录、详情、批量更新、模态框、菜单、焦点、复制、反馈、侧栏和界面缩放。
- 平台与交付，覆盖窗口材质、缩放、滚轮、动效、构建、资源、IPC、Demo、测试和约束文档。交叉检查延迟、并发、重试、失败与恢复。

### 已确认问题

#### R01 · 中 · Tauri 输入路径的中间值能永久改变其他程序的管理范围

- 触发。已有未绑定的 `system_import / external_inplace` 记录 `D:\mine\tool.exe`，同目录另有 `settings.json`。在共享目录输入框全选，键入 `D:\mine2`，让输入依次经过 `D:\mine`、`D:\mine2`。无须在前一个值上停留或离开输入框。
- 后果。输入框最后显示 `mine2`，原程序却长期按 `mine` 下的共享单文件处理，原本不给出的单文件绑定或移除预览变为可用。仍需用户确认，未发现自动删除。末笔保存失败时，界面还可能回退到上一个残缺路径。
- 代码与隔离复现一致。`apps/tauri/src/views/SettingsView/sections/StorageSection.tsx:26-28,94-100` 逐字符提交，`apps/tauri/src/useAppSettings.ts:211-231` 队列确保中间值也写入。切走时 `crates/yezi-core/src/services/settings.rs:209-223` 将旧值写入匹配记录，`crates/yezi-db/src/apps.rs:114-145` 优先使用留存目录。判定点在 `crates/yezi-desktop/src/installer/tools.rs:258-285,391-397`。GPUI 在失焦或回车才写（`apps/gpui/src/views/settings/storage.rs:205-211`）。应只提交确认过的完整目录。

#### R02 · 中 · 自行更新链接永久消失后无法从两端取消管理

- 触发。导入共享目录的自行更新链接，在外部卸载使其永久丢失，刷新“我的应用”，再在详情尝试安装同一 ID。
- 后果。记录隐藏，安装、自动选择、更新三种请求全被拒绝。错误要求先恢复链接再取消管理。若已无程序可恢复，正常界面无法单独解除这条记录。重新导入另一个同 ID 实例属不同操作，见后文。
- 确认依据。`crates/yezi-desktop/src/installer/managed.rs:945-950` 与 `engine.rs:388-397` 分别隐藏和拦截。`apps/tauri/src/views/InstalledView.tsx:432-435,923`、`apps/gpui/src/views/installed/installed_row.rs:738-740` 的入口依赖可见行，卸载失败兜底对这种隐藏项不可达。隔离通过的 `crates/yezi-core/src/installer_e2e_tests.rs:5402-5426` 恰好在第 5421 行绕过界面直接调用 Core。应保留拦截，并让用户可从错误或缺失记录页确认解除。

#### R03 · 中 · Node 批量更新可能主动降级已更新的包

- 触发。检查时全局包为 1.0.0，确认全部更新到 2.0.0。该项排队期间，外部包管理器把同路径的包升为 3.0.0。轮到它执行。
- 后果。仍请求全局安装精确的 `pkg@2.0.0`，包管理器接受后 3.0.0 被降级，界面和历史可以显示更新成功。
- 静态确认。两端传入旧目标（`apps/tauri/src/app/hooks/useUpdatesState.ts:316`、`apps/gpui/src/stores/app_store/install/queue.rs:315,365-386`）。`crates/yezi-desktop/src/installer/engine.rs:651-665` 的 Node 分支提前返回。`node_pm.rs:327-338,438-445,464-493` 只从记录取包名和目录，先运行命令再读本地版本，执行前没有比较。`crates/yezi-scanner/src/types.rs:84-92` 构造精确版本参数。应在执行前重新确认本地包身份和版本，已经达到或高于目标时跳过。没有调用真实包管理器。

#### R04 · 中 · Node 的发布标签可以进入更新清单，却无法通过批量执行校验

- 触发。当前包 1.0.0，registry 查询失败，发布源可用并返回 `v2.0.0` 或 `rust-v2.0.0`。接受“全部更新”。
- 后果。检查认为有更新，执行却在发出命令前报无法确认精确版本。只要继续走该回退，重试仍失败。单项使用 latest 的路径不同。
- 静态确认。`crates/yezi-core/src/services/updates_check.rs:43-58,69-83,126-130` 保留原标签，`crates/yezi-model/src/version.rs:26-38` 比较时去前缀。经 R03 的两端入口，`crates/yezi-desktop/src/installer/node_pm.rs:197-202,467` 对原标签严格解析。应在列入可执行清单前确认实际 npm 精确版本，避免把任意仓库标签直接当作包版本。

#### R05 · 高 · 旧便携凭据会采纳其他应用的新清单，确认卸载 A 实际删除 B

- 隔离复现。两个独立数据库使用同一便携根，这也是 stable / preview 数据库隔离而便携根相同时的情形（ADR-0037 第 55 行，`crates/yezi-scanner/src/paths.rs:96-124`）。在库一安装多文件包 A `acme/cli-motrix`，含 `motrix.exe` 和 `a.dll`。把整个目录移走，在库二安装 B `acme-cli/motrix`，含同名主程序和 `b.dll`。两次都落到 `acme-cli-motrix`。刷新库一，按正常预览、确认两步卸载 A。
- 结果。操作前清单明确写着 `app_id="acme-cli/motrix"`，库一仍显示 A。操作后实测 `B_program_exists=false B_dll_exists=false B_still_registered=true`。B 专属 DLL 也被删除。测试只用了私有目录、两个 SQLite 库和合成 PE。
- 根因。`crates/yezi-model/src/path_utils.rs:37-56` 的短名允许碰撞。`crates/yezi-desktop/src/installer/managed.rs:662-673,761-769` 认精确路径存在。`protected.rs:124-165,175-200,403-412` 在有旧凭据时跳过 owner 校验，直接采纳当前清单，而 `protected.rs:35-56` 只能排除本库其他记录。`uninstall.rs:631-635,784-786` 使用这组文件。`engine.rs:992-999` 更新也使用同一解析器，但未实测更新破坏范围。
- 处理边界。当前清单显式声明另一 ID 应直接中止。仅让清单读取返回错误仍会在 `protected.rs:163` 回退旧名单，继续触及两者同名的文件。需覆盖旧凭据、新清单冲突和启动、更新、卸载三条路径。

#### R06 · 高 · 多程序归档中辅助程序会被当作新版主程序覆盖已安装文件

- 隔离复现。先安装共享单文件 `acme/tool` v1 的 `tool.exe`，再走正常更新到 v2。新 ZIP 含有安装器标记的 `setup.exe` 和合法的独立 `helper.exe`。两个包都由本机测试 HTTP 服务提供并通过校验。
- 结果。实测更新返回成功，记录为 2.0.0，原 `bin\tool.exe` 逐字节等于 `helper.exe`。下次启动实际运行辅助程序。未执行任何合成文件。
- 根因。`crates/yezi-desktop/src/installer/engine.rs:886-901,949-953` 把原位更新送入 `single_file.rs:587-606,693-717`。多个候选触发新识别器，`single_file/program.rs:94-124` 把校验不通过的候选留在 `refused`，只要另有一个通过就忽略它。安装器会在 `single_file.rs:444-460` 被排除，剩余程序无须证明与原入口有关。此前遇到多程序会拒绝。现有 `crates/yezi-core/src/installer_e2e_tests.rs:5309-5350` 分别测双合法程序和单安装器，没测组合。应在不能确认主程序时拒绝替换。

#### R07 · 中 · 预览显示的安装目录未随确认请求固定

- 触发。用默认共享设置预览 A，确认后让任务排队，此时保存共享设置 B 再让任务执行。另一种情况是预览空的便携目录后，有其他程序在其中写入文件。
- 隔离结果。前者预览 `bin-1`，实际写入 `bin-2\tool.exe`。后者预览 `acme-tool`，实际安装到 `acme-tool-2`。没有覆盖占位文件，但用户确认的位置可能变成另一目录，前者可跨到完全不同的路径。
- 依据。`crates/yezi-core/src/services/installer_install.rs:154-178` 只返回展示数据，`apps/tauri/src/components/AppDetailModal/InstallLocation.tsx:101-102` 与 `apps/gpui/src/modals/install_location.rs:236-260` 只回传手选值。`crates/yezi-desktop/src/installer/engine.rs:412-427,447-458,838-855` 重新读设置，`plan.rs:1462-1464` 重挑目录。防止旧预览响应覆盖新响应并未绑定提交。建议在目标发生变化时重新确认。

#### R08 · 中 · 共享目录嵌套在便携根下时逐文件扫描被整目录去重吞掉

- 触发。Linux 将便携根设为 `/home/u/Apps`，共享目录设为 `/home/u/Apps/commands`，平铺两个可匹配、可执行且无其他来源的程序，扫描导入。
- 后果。两个共享候选都被过滤，至多留下一条便携目录候选，无法分别导入。该布局本身允许使用。
- 静态确认。`crates/yezi-scanner/src/lib.rs:82-88,239-243` 先处理便携目录，`custom_paths.rs:211-226,243-282` 取任一主程序并登记其父目录。后续 `custom_paths.rs:408-429` 产生的各文件均命中 `registry.rs:232-243` 的祖先覆盖。现有 `crates/yezi-core/src/installer_e2e_tests.rs:1567-1602` 手造请求，跳过了冲突的来源合并。未在 Linux 实机运行。

#### R09 · 中 · 区分大小写的文件系统会把另一目录当成共享目录

- 触发。Linux 设置共享目录为 `/home/u/Mine`，另有已导入且未绑定的 `/home/u/mine/tool` 与同级数据文件，尝试核对单文件更新。
- 后果。只因大小写相同折叠，普通应用目录也可获得单文件绑定预览，后续可能只更新其中一个程序。仍需确认。
- 静态确认。`crates/yezi-desktop/src/installer/plan.rs:120-122,773-782` 不分系统使用 `eq_ignore_ascii_case`，`tools.rs:258-285,391-397` 接受该判定。与 `crates/yezi-core/src/services/scanner.rs:561-567` 和 `settings.rs:215-219` 的路径比较不一致。应按目标文件系统和同一目录身份判断。

#### R10 · 中 · 自动补全会拆散用户已有的配置硬链接

- 隔离复现。在临时目录创建只有少量设置的主配置和硬链接 `yezi.toml`。执行正常配置准备，再修改主配置。
- 后果。实测 `hardlink_sync=false`。主配置仍在，YeZi 却已使用另一份文件，后续由外部配置工具修改的值不再生效。
- 依据。`crates/yezi-net/src/config/template.rs:398-412,422-426,435-463` 规范化路径可以保留符号链接，但临时文件替换只改变这一个硬链接目录项。未检查链接数。多链接目标可跳过自动写并提示。

#### R11 · 低 · 备份切换共享目录的回归用例没有真的切换

- 触发。运行 `crates/yezi-core/src/installer_e2e_tests.rs:1539-1563` 的 backup 分支。传入 `shared_dir=""`。
- 后果。即使备份导入没有保留原目录约束，该断言也能通过。不能据此断言非空备份导入会破坏约束。
- 隔离确认。`crates/yezi-core/src/userdata/mod.rs:230-242` 跳过空串，实测 `settings_applied=0` 且原设置未变。应改用不同的非空值并分别断言全局新值、旧记录的有效目录。

R01 已做额外隔离复现。调用实际保存、预览接口，得到 `actual=…\mine2`，`effective=…\mine`，`allowed=true`，之前该预览为空。

#### R12 · 中 · 失效链接保住了新装入口，批量导入仍能覆盖原关联

- 触发。同一 ID 有自行更新链接及另一来源。链接短暂消失，刷新后扫描并确认导入，保留高置信候选的默认勾选。无需先取消管理。原链接随后恢复。
- 后果。旧安装实例和链接关联被另一来源替代，恢复后不再跟踪原链接。这里有一次用户确认整批导入，界面没有指出会替换隐藏记录。
- 隔离确认。植入失效记录，刷新为空，随后用同 ID 的普通程序走 `import_matched_apps`，结果 `Ok(1), scope=Some(ExternalInplace), old_link_kept=false`。扫描过滤只用 `crates/yezi-core/src/services/scanner.rs:101-109` → `crates/yezi-db/src/apps.rs:72-76` 的可见记录。默认勾选在 `apps/tauri/src/components/AppImportModal.tsx:153-157`、`apps/gpui/src/modals/app_import/mod.rs:146-151`。提交时 `scanner.rs:362-378,511-518` 只检查操作期间的代次和新来源，`crates/yezi-desktop/src/installer/managed.rs:74-82` 删旧再写。应与 R02 配套处理，明确区分新增、替换和取消管理。

#### R13 · 中 · 单文件便携程序取消管理再导入后，既不能绑定也不能更新

- 触发。便携安装只含 `tool.exe` 的 ZIP，取消管理，按扫描结果重新导入原路径，再点更新。
- 隔离结果。正常安装、取消管理与 Core 导入后，`scope=Some(ExternalInplace), bind=false`，更新报“旧安装缺少文件凭据，且不在 YeZi 便携目录中”。本次用导入请求模拟选中扫描结果，未实机操作选择器。
- 依据。`crates/yezi-desktop/src/installer/single_file.rs:724-732,886-895` 只写单文件，短名没有目录清单。`crates/yezi-scanner/src/paths.rs:168-181`、`crates/yezi-core/src/services/scanner.rs:184-193` 正确降为外部来源，`crates/yezi-desktop/src/installer/plan.rs:629-647,784-798` 又因位置改判为自管目录。`tools.rs:258-265,391-397` 关闭重新绑定入口，`engine.rs:984-996` → `protected.rs:132-135` 拒绝目录更新。应允许重新核验该单文件，不能凭名字恢复整目录权限。

#### R14 · 中 · 写入共享目录来源会使已绑定的系统包凭据失效

- 触发。Linux 导入有 DEB 凭据、无卸载命令、布局为 unknown 的 `system_import / external_inplace` 程序。把共享目录设成其父目录再改走。若导入时父目录已经匹配，先存凭据后写来源也有同样问题。保存设置允许输入该值，即使实际共享扫描会跳过它。
- 后果。应用文件还在，YeZi 的启动、更新却在读取凭据时返回 `InvalidQuery`。R01 的中间值也能触发回填。
- 隔离确认。用实际数据库、`save_receipt` 与 `save_setting`，与读取代码相同的凭据关联查询命中从 1 变 0。Linux 入口为静态核验，没有调用系统包管理器。`crates/yezi-core/src/services/scanner.rs:373-378,552-568` 与 `settings.rs:168-174,212-222` 均会写来源。`crates/yezi-db/src/apps.rs:114-130` 不排除凭据绑定，`installer_v12.sql:38-43` 对任何 UPDATE 增加 generation。`crates/yezi-desktop/src/installer/managed.rs:1587-1619,1351-1359`、`engine.rs:493-495` 要求代次一致。应排除已认定的系统包并在事务内最后绑定凭据。

#### R15 · 中 · 收录旧弹窗能删掉已经归档的记录

- 触发。打开草稿 A，后台清单同步收录 A 并归档。保留原编辑弹窗，点删除并再次确认。若旧 ID 被删除后重新建稿，同样没有实例检查。
- 后果。归档页本应只允许复制的本地记录被删，包含未保留在新清单的本地字段。远端清单本身不受影响。
- 静态确认。`apps/tauri/src/views/PendingView.tsx:108,159,361-371` 保留旧对象，`views/pending/PendingDraftDialog.tsx:145-149,187-197` 只传 ID。GPUI 同见 `apps/gpui/src/views/pending/draft_dialog.rs:183-195,502-506`。`crates/yezi-catalog/src/github/catalog_service/sync.rs:406-414` → `crates/yezi-db/src/custom_apps.rs:353-355` 按 ID 删除，不检查第 614 行的归档变化。第 287 行的保护只用于修改。main 的 Tauri 编辑器曾按当前分组重新解析编辑对象。应在删除事务核对预期状态和实例。

#### R16 · 中 · Tauri 导航绕过草稿关闭确认

- 触发。在收录页发起非空搜索，延迟返回，打开草稿修改简介后再返回搜索结果。另一条路径是编辑时收到切换其他页面的 `open_view` 深链。
- 后果。页面被卸载，未保存的输入消失，第一次关闭提醒没有执行。
- 静态确认。`apps/tauri/src/app/hooks/useSearchState.ts:223-232`、`useDeepLink.ts:60-71` → `apps/tauri/src/App.tsx:103-105,652-654`。弹窗状态属于 `views/PendingView.tsx:108,361-371`，保护只在 `views/pending/PendingDraftDialog.tsx:155-163` 的主动关闭函数。应保护导航和异步跳转，或让编辑器独立于页面生存。

#### R17 · 中 · 旧的自定义扫描目录列表会覆盖刚导入的配置（既有问题仍可达）

- 触发。Tauri 设置页加载 A，同页从备份导入 B，不切页再添加 C。GPUI 可先打开设置，再从“导入应用”弹窗改目录，返回缓存的设置页编辑。
- 后果。整表按旧快照写回，新增的目录消失。不会删除目录中的实际文件。
- 确认依据。隔离 React 测试模拟导入事件后实测写回 `[A,C]`。`apps/tauri/src/views/SettingsView/sections/StorageSection.tsx:63-69`、`apps/tauri/src/app/hooks/useCustomScanDirs.ts:19-35,39-47,59-75` 仅按 enabled 变化加载。GPUI 静态路径为 `apps/gpui/src/views/mod.rs:177-184`、`views/settings/storage.rs:191-195,314-323,346-357`、`modals/app_import/mod.rs:252-279`，备份导入会刷新，另一弹窗改动不会。该问题不归因于某一修复提交。

#### R18 · 中 · 换资产重试时丢失仍待核实的官方安装记录

- 触发。Windows 官方程序返回 3010，尚未完成复核，在安装代次不变时从详情改选另一资产或版本，再次进入安装流程。
- 后果。旧的需重启记录和后续核对证据被新回执替换。待验证记录也不在保留集合中。影响同一代次，成功落库并推进代次的普通历史不受此路径影响。
- 静态确认。`crates/yezi-desktop/src/installer/external_check.rs:116-138,176-204` 仅在版本、摘要等相同时复用重启回执，归档 SQL 只接受 failed、cancelled。随后 `crates/yezi-db/src/apps.rs:197-202` 以同一主键替换。应拒绝抢占尚未结束的核对，或在替换前明确保留旧状态和依据。未实跑 Windows 安装器。

#### R19 · 中 · GPUI 盘点已确认安装成功，设置历史仍停在待核实

- 触发。安装进入待核实，展开设置页历史，再到“我的应用”盘点使同一笔安装得到确认，返回设置。
- 后果。任务和安装列表已更新，已展开的历史仍显示先前状态，直到手动刷新或另一笔操作使历史失效。
- 静态确认。`crates/yezi-core/src/services/installer_query.rs:104-111` → `crates/yezi-desktop/src/installer/external_check.rs:658-665` 会改历史。`apps/gpui/src/stores/app_store/library.rs:234-252` 未推进历史版本，`views/mod.rs:177-184` 保留设置实例，`views/settings/storage.rs:179-184`、`views/settings/uninstall_history.rs:72-75` 依赖该版本刷新。常规任务结束在 `stores/app_store/install/queue.rs:815-820` 才推进。

#### R20 · 中 · GPUI 隐藏应用的迟到回应能把删除的草稿重新显示

- 触发。隐藏一个应用，待后台读取旧草稿 A 之后延迟目录搜索。在收录页删除 A 并等到成功，再放行旧搜索。
- 后果。收录列表重新显示 A，下一次操作可能找不到记录。数据库本身没有复活该行。
- 静态确认。`apps/gpui/src/stores/app_store/library.rs:450-471,493-504` 对收录刷新使用序号，但同文件 `:708-736` 的隐藏回调直接覆盖全量条目与目录。这是并发修复未覆盖的既有写入入口。

#### R21 · 中 · 两端标识校验仍允许静默丢掉同平台的前一行

- 触发。编辑程序标识，分别输入 `Windows=app.exe` 与 `windows=app-x64.exe` 两行并保存。
- 后果。重开只剩后一项，前一项不再用于匹配。此行为在 main 也存在，属于本轮防止部分保存时的遗漏。
- 静态确认。`apps/tauri/src/views/pending/draftModel.ts:71-83` 和 `apps/gpui/src/views/pending/draft_model.rs:410-426` 均对键转小写后覆盖。应合并值或定位重复行并拒绝提交。

#### R22 · 中 · GPUI 备份回读覆盖刚输入的目录

- 触发。开始导入备份，延迟设置回读，在共享目录输入框里输入新值但尚未回车或失焦，随后回读完成。
- 后果。输入消失，即使这份备份并未修改该目录。
- 静态确认。`apps/gpui/src/stores/app_store/catalog.rs:522-535` 过滤的是已提交修改，`views/settings/storage.rs:108-119,187-210` 对全部字段强制同步，绕过对正在编辑文本的保护。

#### R23 · 中 · Tauri 退出时尚未发出的同键设置无法被后端等待

- 触发。阻塞第一笔路径保存，再连续输入若干字符，趁首笔 IPC 未返回关闭最后一个窗口。
- 后果。只有首笔进入后端，后续最终值随 WebView 销毁而丢失，重启可能读到半截目录。
- 静态确认。`apps/tauri/src/useAppSettings.ts:217-224` 将下一次 IPC 放在前一笔 Promise 的回调，`components/TitleBar.tsx:196-201` 直接关闭。`apps/tauri/src-tauri/src/commands.rs:1604-1611` 仅已进入的请求取得写许可，`src/lib.rs:238-255` 的退出等待无法覆盖前端队列。未实跑桌面关闭时序。

#### R24 · 中 · 第三方分类子页失去返回大厅的入口

- 触发。扩展清单含足够多同属非预设分类（如 ai）的应用，精选生成该分类货架后点击“查看分类”。
- 后果。正文已进入子页，标题却按大厅显示，返回按钮缺失。Tauri 计数为大厅总量，GPUI 为 0。
- 静态确认。`crates/yezi-core/src/services/recommend.rs:132-134` → `crates/yezi-recommend/src/featured.rs:208,487,598-609` 从实际清单取非空分类。`apps/tauri/src/views/FeaturedView.tsx:215-216` → `CategoriesView.tsx:161-168,191-208`，`apps/gpui/src/views/featured/view.rs:343` → `categories/mod.rs:322-330`、`categories/view.rs:13-31,49-62` 把返回按钮绑定到预设元数据是否存在。应以选中状态决定是否能返回。

#### R25 · 低 · Tauri 语言连续写入失败后选择值与界面语言不同

- 触发。中文界面连续选英文、中文，第一笔延迟成功，第二笔失败。
- 隔离确认。React 钩子实测 `state/actual en-US zh-CN`。选择框与数据库为英文，界面仍是中文。`apps/tauri/src/useAppSettings.ts:89-97,217-245` 跳过旧成功的语言切换，失败回滚又不处理语言。

#### R26 · 低 · Tauri 初始宽度回读可以覆盖正在进行的侧栏拖动

- 触发。延迟偏好读取，先从 220 拖到 250，旧值 264 到达后不再移动直接松手。
- 隔离确认。React 实测 `screen/saved 264px 250`，本次与重启后不同。`apps/tauri/src/components/Sidebar.tsx:172-177` 直接应用加载值，`SidebarResizeHandle.tsx:26-31,53-63` 松手只保存，`services/uiPreferences.ts:36-46,60-63` 的写序号在拖动中尚未变化。

#### R27 · 低 · 旧的复制失败会清除较新的失败提示

- 触发。在 Tauri 分享徽章中先复制深链，延迟返回，再复制 Markdown 并令第二次失败，最后让第一次也失败。
- 隔离确认。两次均未复制成功，错误提示先出现再消失。`apps/tauri/src/components/useCopy.ts:31-38` 对过期请求返回 true，`ShareBadgeModal.tsx:85-86` 无条件覆盖失败状态。`CollectionShareModal.tsx:163-165` 有相同调用方式。实测前者。

#### R28 · 低 · 搜索引导中写出的“记录与备份”找不到入口

- 触发。按待核对提示原样搜索“记录与备份”或 History and backups。
- 后果。两端隐藏实际所在的存储分组，用户无法按提示直接找到核对入口。
- 静态确认。`assets/locales/zh-CN.json:1077,1108,1150` 给出完整名称，`apps/tauri/src/views/SettingsView.tsx:177-185,272-281`、`apps/gpui/src/views/settings/storage.rs:123-140` 未纳入该标题，局部别名不足以匹配完整查询。

#### R29 · 低 · Tauri 行尾管理菜单缺少方向键导航

- 触发。键盘打开“我的应用”或收录行的更多菜单，按上下方向键。
- 后果。方向键不能移动高亮或跳过停用项，需用 Tab。与 ADR-0040 浮层行为和 GPUI 不一致。
- 静态确认。`apps/tauri/src/components/FlyoutMenu.tsx:40-66` 只处理 Escape，`views/pending/PendingRow.tsx:157-185`、`views/InstalledView/InstalledItemActions.tsx:207-238` 和 `views/manage/ManageMenuItem.tsx:24-40` 未补方向键逻辑。GPUI 的 `apps/gpui/src/components/flyout_menu.rs:224-239` 实现了步进。

#### R30 · 低 · Unix 非普通配置文件可能阻塞启动

- 触发。用户数据目录的 `yezi.toml` 是没有写端的命名管道，或符号链接指向这种管道，正常启动。
- 后果。主启动流程在读端打开时等待，不能进入界面，即便更高优先级配置存在。
- 静态确认。`crates/yezi-core/src/runtime.rs:347-354` → `crates/yezi-net/src/config/template.rs:344-346,398-406,422-426` 对现有路径直接打开读取，未使用 `config/mod.rs:166` 加载时的普通文件检查。未在 Unix 上运行挂起测试。

### 第一阶段交叉检查与证据界限

- R11 补做非空备份对照，实际 `settings_applied=1`，全局读到新目录，旧记录仍指向旧目录。已确认的是原测试没有驱动迁移。
- 需要实机验证的疑点包括 GPUI 创建仓库草稿的迟到回应可能盖住后开的安装确认（`apps/gpui/src/views/pending/repo_dialog.rs:89-114,139-141`、`stores/app_store/navigation.rs:71-74,89-95`、`modals/modal_host.rs:296-316,675-688`）。保活的底层实体仍可推入新弹窗，不代表用户授权被绕过。
- 两个进程同时开同一个旧库，`crates/yezi-db/src/schema.rs:541-545,1005-1015` 先读缺列再 ALTER 的交错在独立 SQLite 连接可产生重复列错误。尚未证实两个正常启动实例能在单实例控制前抵达这一窗口，列为升级疑点。
- ADR-0040 的安装位置描述与两端保留的快捷安装可能有适用范围差异。精选主按钮仍走快捷安装，未将其单独定性为缺陷。第三方源码只按指定补丁核查。未用当前测试结果推断未经覆盖的交互正确。
- 至此封存独立审查结果，以下再按旧报告编号核对。

## 第二阶段 · 原报告的复核与旁路

旧报告审查端点为 `94f4be21`。以下的 F 编号沿用原报告。完整表在文末。这里补充第一阶段没有覆盖的剩余路径，避免重复计数。

#### R31 · 高 · F02 写前复核结束后保存仍可能被覆盖

- 触发。已有缺字段的配置，启动补全已读第二次内容并核对身份。恰在核验结束、临时文件替换目标前，编辑器完成保存。
- 后果。刚保存的有效内容被基于旧值的补全文件覆盖。普通的早期保存和原链接改指 B 已受保护，剩余窗口比原报告窄。
- 受控交错复现。`crates/yezi-net/src/config/template.rs:435-463` 的检查到第 456 行结束，Windows 第 460–461 行释放两个句柄，第 463 行按路径替换。在仓库外测试模块复制该函数，仅在 persist 前插入一次对临时配置的独立写入 `value = 9`。最终文件为 `value = 1` 和补全注释。该试验验证可发生的顺序，未测自然碰撞频率。Unix 不能靠锁住旧文件阻止其他进程以重命名换掉目录项。
- 原测试 `template.rs:474-522` 均在进入替换函数前制造变化。若不能做有条件替换，应保全实际被换走的内容并能识别冲突，避免仅再增加一次同类检查。

#### R32 · 高 · F15 扫描后改设置、再确认导入仍能把共享目录当成独占目录

- 触发。A 为名叫 `mine` 的普通共享目录，只放 `tool.exe` 和无关 `settings.json`。先扫描 A，保持结果，在确认导入前使在途设置写入生效，改为 B。再导入 A 的普通程序，用带同名主程序和新增 `extra.dll` 的 ZIP 更新。
- 隔离确认。实测共享扫描得到 1 项，按两端普通来源请求形状调用真实导入，单文件绑定预览为空。无绑定令牌的正常更新成功，`bind=false, extra=true, changed=true`。原程序被替换，额外 DLL 写入原共享目录。没有观察到覆盖同名用户附件。已复现核心时序，未在原生窗口内调度设置写入。
- 依据。`apps/tauri/src/components/AppImportModal.tsx:84-103`、`apps/gpui/src/modals/app_import/model.rs:81-119` 只为链接带上预期目标。此时 `crates/yezi-core/src/services/settings.rs:212-222` 尚无记录可保护，`services/scanner.rs:511-516,560-568` 仅凭确认时的设置认定来源。`crates/yezi-desktop/src/installer/plan.rs:801-812,1312-1321` → `engine.rs:1394-1407` → `inplace.rs:502-505,518-540,559-566` 允许独占目录覆盖。应绑定扫描期来源，失配要求重扫。

#### R33 · 中 · F16 Linux AppImage 仍可安装进非空的用户目录

- 触发。占满 `owner-repo` 到 `owner-repo-9`，第一目录留有用户配置但没有同名 AppImage，正常选择 AppImage 安装。
- 后果。新程序会落入第一目录，破坏隔离。这里没有证据表明已有配置本身被覆盖。
- 静态确认。`crates/yezi-desktop/src/installer/paths.rs:20-29` 用尽后返回首目录，`plan.rs:1462-1474` 为 AppImage 生成单独策略，绕开 `engine.rs:974-1001`。第 1618、1654–1666 行传入无旧凭据的目标，`platform/linux.rs:428-440,485-504,533-568` 只校验文件不存在和父目录可用。两端 `apps/tauri/src/utils/appHelper.ts:192-195`、`apps/gpui/src/utils/app_helper.rs:53-71` 将它与位置弹窗的三种便携类型分开。未在 Linux 发布真实程序。

#### R34 · 中 · F20 Tauri 离开并重进收录页会丢失预填操作的互斥

- 触发。提交 A，延迟生成 URL。切页再回来，提交 B，先返回 B 再返回 A。把最后打开页面的链接贴回当前弹窗。
- 隔离确认。jsdom 卸载并重挂页面，模拟浏览器打开和提交，观察到打开顺序 B、A，标记的却是 B。只有用户粘贴并确认后才会写错记录。未实际打开或提交外部 Issue。
- 依据。`apps/tauri/src/views/PendingView.tsx:108-112,183-198,340` 将锁存在页面，`apps/tauri/src/App.tsx:652-654` 会卸载整个实例。`views/pending/submitPrefillFlow.ts:78-79,118-124` 仍发起旧页面的打开操作，回填回调却只指向已卸载实例。`PendingIssueDialog.tsx:29-41` 按当前条目提交。需跨页面保存请求身份或在副作用前取消过期操作。

#### R35 · 中 · F12 Windows 无写权限的目录仍通过预览

- 触发。在私有目录内建立允许读取和列举但拒绝创建文件及子目录的目录，选择为共享目录。
- 隔离确认。实际 Core 返回 `Ok(Some(InstallDirPreview))`，同一进程尝试创建测试文件得到 `PermissionDenied`。两端会允许确认，直到下载后发布才失败。
- 依据。`crates/yezi-desktop/src/installer/single_file.rs:96-120,136-160` 检查目录、重解析点，写权限检查只在 macOS，`inplace.rs:74-112` 仅 Linux 另查写权限。此处与 R07 确认后落点变化不同。

#### R36 · 低 · F17 官方安装延迟核实仍有历史细节写入空窗

- 触发。官方更新 v1 → v2 先进入待核实，后续盘点确认成功。在完成事务刚提交、补写历史的调用前终止进程。
- 后果。安装及 completed 状态持久化，但原版本、最终目标或动作信息仍可能缺失，重启不再按待核实处理。
- 静态确认。`crates/yezi-desktop/src/installer/external_check.rs:623-663,676-705` 在事务内标记完成，退出事务后才调用 `activity.rs:49-67` 补写。目录发布与单文件恢复的原问题已处理。未对真实系统安装进程注入中断。

#### R37 · 中 · F02 补全替换未保留 Windows 文件的单独访问控制

- 触发。把用户配置设为不继承父目录权限，内容需要补全，正常启动。
- 后果。新配置重新继承目录权限。若父目录更宽松，原有的逐文件限制可能失效。未验证其他账号实际读取。
- 隔离确认。私有测试目录里，补全前 `AreAccessRulesProtected=True`，调用未改动的配置准备入口后为 `False`。`crates/yezi-net/src/config/template.rs:436-444,463` 只把标准库权限复制给新临时文件，未保留原安全描述符。此项独立于 R10 的硬链接断开。

补充验证。R15 已在 jsdom 将列表重载成已归档行，再确认旧弹窗仍向后端发出该 ID 的删除。R18 已用真实回执准备函数和隔离数据库模拟 3010 后换版本，结果为 `replay=false, len=1, statuses=["install_needs_verification"]`，旧的重启行已消失。R21 在 Tauri 解析器上实测只保留第二个程序。

## 第三阶段 · 专查三轮修复的回归与遗漏

用日志标出的高、中、低三组意图和最后的 F31 追补作为检查索引，重新沿最终文件检查不同入口、未完成状态、原有数据库和交错时序。下表区分修复本身带来的行为和原本就存在、此次仍未处理的入口。编号仅用于定位，风险高低见各项。

| 修复组 | 复查结论 |
|---|---|
| 高风险组 `52661638` | 最危险的是有凭据和无凭据的入口不一致。无凭据时错仓库已降级为外部程序，有旧凭据时仍可采纳明确属于别人的文件清单（R05）。新程序识别保住了版本前缀，却仍能把安装器旁的辅助程序作为更新内容（R06）。共享来源写入与安装代次、旧记录回填、新扫描快照的组合见 R01、R09、R14、R32。配置写前重查未覆盖最后替换窗口（R31），自动替换自身还有 R10、R30、R37。 |
| 中风险组 `bc99b246` | 新的精确版本约束在 Node 分支带来降级与格式不一致（R03、R04）。安装位置等待预览后，确认值仍未固定，Windows 可写性和 AppImage 另有入口（R07、R33、R35）。单文件与目录重新纳管结果分叉（R13）。串行保存能防乱序，但退出和语言回滚仍有缺口（R23、R25）。草稿写入的状态和并发保护未覆盖删除、跨页副作用和规则操作（R15、R20、R34）。 |
| 低风险组 `7ef35e06` | 失败和取消归档不涵盖待核对与重启记录（R18）。常规任务完成、后台复核和异常退出补写须分开看（R19、R36）。保护了残缺标识的主动关闭，未涵盖重复键和路由卸载（R16、R21）。最近浏览的内容新旧和隐私遮罩就绪是两件事（R38）。 |
| 末次追补 F31（`6ca70e00`） | 拦截新装是有效的。永久丢失时用户无法解除（R02），临时失效时同 ID 的导入却能替换原记录（R12）。不能只通过恢复“隐藏即视为未安装”的行为解决前者。 |

#### R38 · 中 · Tauri 详情刷新可在清空遮罩加载前短暂显示已清空的浏览记录

- 触发。之前清空过“继续查看”，持久化的 `ui.recent.views_mask` 有清空时间，本地旧缓存为空。下次启动延迟偏好读取，迅速打开一个应用，详情的最近列表先返回，再关闭详情。
- 后果。旧浏览项可能在遮罩和配置就绪前重现。读取成功后会重新过滤。若偏好读取失败，降级读取空的本地值仍会留下这些记录。这是启动与详情联动的既有隐私边界，不表示清空应当删除画像数据。
- 依据。`crates/yezi-core/src/services/history.rs:72-84` 返回浏览数据。`apps/tauri/src/app/hooks/useDetailCacheSync.ts:254-261,649-651,750-775` 不等待遮罩，`app/selectorsCatalog.ts:201-214` 立即过滤，`services/uiPreferences.ts:33-51,68`、`services/recentViewsMask.ts:18-25,51-61,95-98` 未加载时按空遮罩处理。`app/hooks/useAppSubscriptions.ts:189-201` 等待两者完毕才再次过滤。隔离 jsdom 中同一条已清空数据在加载前后经过真实选择函数，行数为 1 → 0。未录制原生首屏。

### 相邻路径的交叉验证

- R08 补测 Windows。临时便携根下的共享子目录 `motrix` 含 `motrix.exe`、`OpenCode.exe`。真实共享扫描产生 2 条，以生产顺序交给 `SourceAccumulator` 后只剩 `[("motrix", PortableDir)]`。该例无需系统扫描或真实应用。
- R20 另一条相同入口是 `apps/gpui/src/modals/rules_manager/mod.rs:313-335`，先读自建条目再等待目录，回调直接写入两份快照。R24 用非内置分类在 Tauri jsdom 确认正文展示且“返回分类”不存在。R28 实测搜索前标题存在，输入完整名称后消失。
- 区分 R05 和 F07 原例。在没有旧凭据时，将 A 的包按冲突的 B 重新导入，实测为 `ExternalInplace`。另将完整的多文件包安装到 `acme-tool-2`，取消管理、重新导入并成功原位更新到 2.0.0，原首目录配置未改。两条对照把风险范围分别限定到旧凭据的处理和单文件的重新纳管。
- R03 的影响取决于执行时包管理器能否成功安装指定旧版本。R05、R06、R32 均已在临时文件上看到实际文件变化。R31 是在明确的核验与替换边界插入一次确定性的独立写，不能推算自然发生率。

## 功能覆盖清单

| 范围 | 追踪到的行为及证据 |
|---|---|
| 便携目录、旧安装迁移 | 短名、旧仓库名与完整哈希、编号、清单、无凭据重新导入、冲突及升级。R05、R13、R33。 |
| 位置与安装 | 两端详情、手选与默认目录、预览失败、确认、队列、共享与单文件、ZIP、tarball、macOS 应用包。R06、R07、R35。 |
| 下载、更新和失败重试 | 选包、暂存、校验、缺少校验值的二次确认、批量清单、精确版本、失败重试、取消。R03、R04、R18。 |
| 原位发布与恢复 | 文件锁、目录所有权、回滚、单文件日志、发布事务、提交后中断、延迟核实。R05、R06、R32、R36。 |
| 平台安装分支 | Windows 官方安装与应用包、Node、DEB、RPM、AppImage、macOS 应用包涉及的规划和回执。R03、R04、R14、R18、R33。仅平台可达分支静态审查，未运行真实安装器。 |
| 扫描与导入 | 系统、便携、共享、自定义、Node，程序与链接去重、平台与命令名、默认勾选、来源变化、事务提交。R01、R08、R09、R12–R14、R32。 |
| 自行更新与我的应用 | 盘点、隐藏与恢复、启动、版本探测、锁定、跳过、批量更新、详情动作、取消管理。R02–R05、R12、R19。 |
| 卸载、清理与历史 | 卸载确认、清单权限、备份和保留条件、旧 JSON、恢复、删除、分页、同秒排序、异步刷新。R05、R18、R19、R28、R36。 |
| 用户配置 | 新建、旧名迁移、注释段头、补全、编译锁、越界值、符号链接、硬链接、写入竞争和权限。R10、R30、R31、R37。 |
| 设置与数据 | 路径、语言、主题、缩放、网络和清单源、设置队列、导入回读、合并导出、旧版 v1、收藏、关注、草稿、失效记录。R01、R11、R14、R17、R22、R23、R25。白名单未纳入令牌，已装列表只随备份导出。 |
| 收录 | 列表与标签、仓库补全、手填、编辑、校验、删除、收录、提交、回填、退回、归档、与目录同步竞争。R15、R16、R20、R21、R34。 |
| 发现与详情 | 精选、主推、兴趣、继续查看、分类、平台筛选、最近发布、趋势、星标、广场、讨论、搜索、详情、README、图片和更新日志。R24、R38，图片正文见 F24。 |
| UI 交互 | 侧栏、标题栏、折叠和拖宽、页面列宽、卡片、对话框、计数、Tab 与 Esc、菜单、复制、通知堆叠和计时。R16、R26–R29。 |
| 窗口和平台补丁 | 材质与主题联动、无边框、边缘命中、键鼠切换、平滑滚轮与减弱动效。第三方限指定 6 文件的差异，滚轮纯计算 4 项通过。 |
| 边界与交付 | Core 服务、门面、Rust 数据模型与数据库、Tauri 桥和请求参数、GPUI 回调与缓存、Demo、编译配置、文档约束与回归夹具。Tauri 类型检查、布局、计数、IPC、Demo 在全量套件内。 |

## F01～F35 修复复核表

“原例已修”表示旧报告给定条件在最终实现中已被处理，不等于整个功能没有其他问题。“仍有遗漏”表示同一保护目标仍有可达的失效路径。独立问题以 R 编号关联，不重复累计。下表省略的安装器文件前缀为 `crates/yezi-desktop/src/installer/`，Tauri 和 GPUI 文件分别相对 `apps/tauri/src/` 和 `apps/gpui/src/`。行号均为最终版本。

| 编号 | 复核结论 | 依据、对照与剩余范围 |
|---|---|---|
| F01 | 仍有遗漏 | `single_file/program.rs:177-202` 先识别程序与库，版本前缀双程序及 DLL 混包测试通过。但第 101–120 行忽略被拒的候选，换成安装器和辅助程序仍会覆盖主程序，见 R06。 |
| F02 | 仍有遗漏 | `crates/yezi-net/src/config/template.rs:422-463` 能发现核验前保存、同内容换文件和链接改指，最后核验后仍可丢写，见 R31。硬链接、访问权限另见 R10、R37。 |
| F03 | 原例已修 | `crates/yezi-scanner/src/linked.rs:18-35,48-65` 与 `managed.rs:106-116,667-669,945-955,1317-1324` 重验链接类型、真实目标并启动解析所得路径。探测和手改有 Core 拒绝分支。 |
| F04 | 原例已修 | `crates/yezi-net/src/config/override_guard.rs:152-165,324-330` 在整份配置反序列化前隔离负数和错类型，再处理越界。与关闭官方清单源并存的测试 `config/tests.rs:864-883` 通过。 |
| F05 | 原例已修 | `external_check.rs:119-137,173-190` 在一个事务移动失败、取消回执并预留新键，事务失败回滚测试通过。另有未终结的旧回执被覆盖，见 R18。 |
| F06 | 原例已修 | `crates/yezi-db/src/lifecycle.rs:131-144,276-292` 读取和维护均使用 created、rowid 逆序，同秒边界测试通过。 |
| F07 | 仍有遗漏 | `crates/yezi-model/src/path_utils.rs:15-33`、`crates/yezi-core/src/services/scanner.rs:184-193` 和 `protected.rs:386-412` 拦住原无凭据错认。隔离对照为外部来源。有旧凭据时仍能跨 ID 删除，见 R05。 |
| F08 | 原例已修 | `managed.rs:971-975,1370-1378,1441-1450` 在便携入口丢失时停止按名称回退，覆盖盘点前和隐藏后。精确路径被别的应用占用是 R05 的另一前提。 |
| F09 | 原例已修 | Tauri `components/AppImportModal.tsx:84-94` 和 GPUI `modals/app_import/model.rs:81-108` 均保留预期链接目标。`crates/yezi-core/src/services/scanner.rs:313-339,506-518` 在提交前对失效、换成普通文件或改指报错，整批中止。 |
| F10 | 原例已修 | `crates/yezi-model/src/path_utils.rs:222-237` 先比较末四个字节，确认 ASCII 后缀才切片。`single_file/program.rs:139-158` 有仓库名回退，中文名用例通过。 |
| F11 | 原例已修 | `paths.rs:41-79` 与 `plan.rs:877-885,1444-1459` 共用显式应用包判断和父目录规则。两端对共享预览为空隐藏选项。macOS 规划测试通过，未实测挂载或安装。 |
| F12 | 仍有遗漏 | Tauri `components/AppDetailModal/InstallLocation.tsx:38-69,101-102` 和 GPUI `modals/install_location.rs:132-161,210-212,236-260` 等最新预览，普通文件被拒。Windows 写权限遗漏及最终目标漂移见 R35、R07。 |
| F13 | 仍有遗漏 | Tauri `app/hooks/useInstallState.ts:188-198,371-403,658-664`、GPUI `stores/app_store/install/queue.rs:280-283,315,386` 保留目标，`engine.rs:684-691`、`approval.rs:62-71` 约束远端和重试，v2 变 v3 的原用例通过。提前分流的 Node 见 R03、R04。 |
| F14 | 原例已修 | Tauri `services/api/installer.ts:45-47,81-84,347,355` 发变更事件，`views/SettingsView/sections/UninstallHistoryRow.tsx:39-78` 忙时记版本、空闲后重读。GPUI 的延迟核实另见 R19。 |
| F15 | 仍有遗漏 | `crates/yezi-core/src/services/settings.rs:203-223` 和 `services/scanner.rs:560-568` 在导入后保留来源，非空备份对照通过。扫描与提交间改变设置仍可扩大更新范围（R32）。另见 R01、R11、R14。 |
| F16 | 仍有遗漏 | `single_file.rs:665-675,724-732,874-878` 在暂存前和发布前查空，九个目录用尽的单程序测试通过。Linux AppImage 落入另一策略，见 R33。 |
| F17 | 仍有遗漏 | `engine.rs:1278-1325` 在提交前登记，`single_file.rs:842-869,885-894` 和 `startup.rs:179-195,347-392` 对已核实的中断更新恢复旧版本。官方安装异步复核仍在事务外补写，见 R36。 |
| F18 | 原例已修 | `publication_engine_tests.rs:205-211,309-334` 断言初始安装基线与记录 ID，回滚保留 1 行，提交后检查 3 行及其类型。静态核对，未运行 Linux 进程中断。 |
| F19 | 仍有遗漏 | `crates/yezi-db/src/custom_apps.rs:278-292` 在写事务内拒绝已收录或归档条目的 Edit。忙碌行也有限制。旧编辑器另有按 ID 无条件删除的入口，见 R15。 |
| F20 | 仍有遗漏 | Tauri `views/PendingView.tsx:109-112,183-198,253-255,340` 与 GPUI `views/pending/mod.rs:206-213,269-276,315-356` 阻止同一视图并发发起。Tauri 卸载重建后仍会错配，见 R34。 |
| F21 | 原例已修 | `crates/yezi-db/src/custom_apps.rs:299-323` 在创建或移入事务内查远端目录，`crates/yezi-core/src/services/catalog_draft.rs:108-130` 将冲突转成已收录结果。延迟保存时重新检查目录的测试通过。备份恢复是另一路径，见未验证事项。 |
| F22 | 仍有遗漏 | Tauri `views/pending/usePendingDraftEditor.ts:74-79,104-111` 和 GPUI `views/pending/draft_dialog.rs:334-337,422-428` 比较原文并拒绝缺平台、缺程序。重复键仍丢值，路由卸载绕过关闭提醒，见 R21、R16。 |
| F23 | 原例已修 | Tauri `services/normalizeId.ts:84-92,163-173` 的 GitHub 解析保留大小写，`views/PendingView.tsx:353-357` 传递原 owner、repo。规范化 ID 仍小写。 |
| F24 | 原例已修 | GPUI `components/markdown_html.rs:187-234,823-839` 记录图片后说明起点并保留到段末，`components/markdown_view.rs:1121-1123` 渲染 caption。未实机加载远程图片。 |
| F25 | 仍有遗漏 | Tauri `useAppSettings.ts:211-238` 串行化同键写，原乱序、双失败已修。每一中间值的副作用、退出未发写入和语言回退分别见 R01、R23、R25。 |
| F26 | 仍有遗漏 | GPUI `views/settings/storage.rs:108-119,179-184,232-248` 普通失败回滚只替换未继续编辑的值。备份回读的强制同步仍可能覆盖新输入，见 R22。 |
| F27 | 仍有遗漏 | GPUI `stores/app_store/library.rs:450-504` 在回执重叠时先合并本条再刷新。隐藏操作和规则管理的快照未参加同一检查，见 R20。 |
| F28 | 原例已修 | Tauri `app/hooks/useCustomApps.ts:48-59,102-115,133-154` 先应用单行，再加载列表，失败保留已确认状态。`views/pending/reportCommitted.ts:18-19` 告知刷新失败。 |
| F29 | 仍有遗漏 | Tauri `app/hooks/useAppSubscriptions.ts:182-202` 与 `useDetailCacheSync.ts:254-265,649-651,750-775` 用读取序号保护新记录，旧配置不会覆盖详情刷新结果。清空遮罩到达前仍可能显示旧记录，见 R38。 |
| F30 | 原例已修 | `crates/yezi-scanner/src/custom_paths.rs:63-72,473-496` 保留 python3.11、python3.12 等完整命令名。仍按 ASCII 小写分组，Unix 仅大小写不同的名称未实机验证。 |
| F31 | 仍有遗漏 | `engine.rs:388-403` 读持久记录，Install、Auto、Update 均在下载前拒绝。原本的疑点在新装入口已经消除。解除隐藏管理及同 ID 重新导入见 R02、R12。 |
| F32 | 原例已修 | `plan.rs:773-786` 优先识别共享目录的外部程序，`tools.rs:258-285` 提供核对。路径仅包含 yezi-apps 的隔离用例通过。实际位于便携根下的扫描去重问题见 R08。 |
| F33 | 仍有遗漏 | `crates/yezi-scanner/src/paths.rs:168-181`、`protected.rs:386-398` 和 `engine.rs:554-578` 识别编号清单并提前锁目录。多文件重导后更新实测通过，短名单文件仍无重新绑定路径，见 R13。 |
| F34 | 原例已修 | `managed.rs:1370-1378` 在可见列表为空时再查持久记录，阻止自行更新项同名兜底。`managed_tests.rs:730-761` 对缺失与隐藏状态的原有用例通过。 |
| F35 | 原例已修 | Tauri `demo/handlers/installer.ts:138-162,222-247,307-316` 预览和新装共用目录解析，显式 ZIP、共享目录与便携目录的 `demo/handlers/demoStore.test.ts:121-150` 已随全套通过。 |

## 验证记录与未验证事项

### 已执行

- 基于 `git archive 6ca70e00` 在仓库外建立一次性副本。将用户主目录、应用数据、临时目录和编译产物指向私有测试树，用 Rust 实测主目录和临时目录的解析。数据库、配置、下载、共享目录、快捷方式与备份用测试路径，网络用本地桩，外部打开操作用模拟接口。没有针对真实用户目录安装、删除、覆盖或修改权限。
- 原始 Tauri 副本执行 `tsc --noEmit --incremental false`，0 个诊断。Vitest 全套 190 个文件、2,210 项通过。测试过程有 React act 提示，未据此判定 UI 行为无误。自行增加的复现用例在另一副本执行，不混入此数。
- Windows x64 使用离线、锁定依赖的 Rust 测试构建，测试构建将第三方依赖优化级别临时降为 0。原有定向用例共 196 项通过，其中 Core 59、Desktop 47、Net 70、DB 8、Scanner 8、Model 4。另单独编译并通过 GPUI 滚轮纯计算测试 4 项。首轮 5 项因临时目录继承可被其他用户写入的权限被备份保护拒绝，收紧**临时树**权限后原样复跑通过。未改产品保护逻辑。
- 额外复现包括双库碰撞卸载、混合归档升级、确认前后变更位置、失效关联、导入顺序、系统凭据代次、补全竞争、访问权限、硬链接和扫描去重。React 额外用受控 Promise、重挂视图和内存桩验证回填错配、归档删除请求、语言、复制、扫描列表、侧栏、分类、历史搜索及浏览遮罩。复现实验断言的是观察到的异常结果。通过这些断言意味着问题得到复现。
- 对照用例与原报告分开记录。R05 和 R06 复用 `crates/yezi-core/src/installer_e2e_tests.rs:791-803,2041-2086,5208-5230` 的临时状态、合成 PE、本地发布服务与确认流程。R31 在单独测试模块复制最终替换函数并在最后一次校验后安排写入，未改变仓库实现。

### 未验证与疑点

1. 没有启动两套完整桌面程序。GPUI 除独立滚轮测试外按源码和已有测试逻辑核查，未构建 GPUI 完整客户端或运行其全套测试。Tauri 通过的是前端套件，没有打包运行 WebView。不能据此判定所有原生焦点、辅助技术、剪贴板、窗口命中、主题、DPI、滚轮和动画行为。
2. 未在 Linux、macOS、不同版本 Windows 上实跑发布、包管理器和断电恢复。没有操作真实注册表、真实系统包、用户应用、远端 Issue 或在线清单。R14 验证到真实 SQLite 代次关联，Linux 的实际表现按代码推演。R33、R36 与 F18 均未做目标平台进程级验证。
3. 第一阶段标出的 GPUI 弹窗抢焦、双进程旧库首次补列、快捷安装适用范围仍属疑点或产品边界。未把这些推断列入确认数。配置最后一次检查到替换之间的自然并发概率没有量化。
4. F21 的联网创建有事务保护。备份恢复另走 `crates/yezi-core/src/services/history.rs:253-262`、`services/catalog_custom.rs:303-317` 和 `crates/yezi-catalog/src/github/catalog_service/sync.rs:335-339` 的完整载荷 upsert。是否应该拒绝恢复已经在官方目录出现的 ID，现有恢复契约与新建契约不同，未按新增回归计入。
5. F30 的数字点后缀已有实现和测试。Unix 大小写敏感目录中仅大小写不同的命令以及兼容层的同名 .exe，与 Windows 脚本去重规则的边界还应在目标平台确认。未把它们算成新的独立故障。

### 隔离目录与工作区状态

审查结束时，分支仍为 `ui-redesign`，HEAD 为 `6ca70e00`，工作树及暂存区均无已跟踪文件差异。仓库只新增本报告，保留原有的 `report.md`。自动审批拒绝删除仓库外的隔离目录，返回的原因为策略阻止，Cargo 也因缺少有效的 `CACHEDIR.TAG` 拒绝清理。临时副本与测试输出仍在 `Z:\rust_workplace\yezi-audit-9981d38e`，约 1.96 GB。两份临时前端副本的 node_modules 下含指向原仓库依赖的目录联接，清理时须避免递归进入联接目标。
