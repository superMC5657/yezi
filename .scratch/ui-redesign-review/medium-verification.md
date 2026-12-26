# ui-redesign 中风险修复复核

P1 合并基线为 `b2c353d8`，与原 `8c3ddda4` 具有相同的 Git 文件树 `a1738fea5a17c266ab3ffb0b4ab079cea88340f5`。中风险修复提交为 `b8c37fa9`。本次逐项核对 `review-v2.md` 的 26 项中风险。保留原始审查报告及其发现时的行号。

## 复现与修复边界

表中路径相对于仓库。每项先用隔离用例验证风险，再修复并检查关联调用。表内分别标注了不同于原报告的复现点和原生平台限制。R37 的最终文件权限已由 P1 保留，补测时在写入临时副本这一步复现了权限差异。

| 项 | 隔离复现和复核结果 | 主要回归用例位置 |
|---|---|---|
| R01 | 手输路径的前缀不入库。回车、整行失焦、选择器引发的同步失焦、取消和卸载分别核验。 | `apps/tauri/src/views/SettingsView.test.tsx` |
| R02 | 两端在「导入应用」中单独列出不可用链接，无候选时仍能确认取消管理。只移除相同安装实例的记录，恢复、重建时拒绝旧确认，也覆盖循环链接。 | `crates/yezi-core/src/services/self_managed_tests.rs`、`apps/tauri/src/components/AppImportModal.test.tsx`、`apps/gpui/src/modals/app_import/tests.rs` |
| R03 | 排队期间包从 1.0.0 升至 3.0.0，执行前复核原目录、包名和版本，发现已超过确认的 2.0.0 时，两端跳过并刷新，不启动包管理器，也不记为更新成功。 | `crates/yezi-desktop/src/installer/node_pm_tests.rs`、`crates/yezi-core/src/services/updates_check.rs`、两端安装队列测试 |
| R04 | 发布标签只能经 registry 核实同包同版本后成为精确目标。旧库的裸数字标签也缺少来源，升级时一次性清除 Node 更新缓存，保留安装记录与其他方法缓存。 | `crates/yezi-db/src/schema_tests.rs`、`crates/yezi-desktop/src/installer/node_pm_tests.rs` |
| R07 | 预览最终目录随请求、排队、批准和重试传递。默认路径变化、手选路径及编号候选被占均有对照。 | `crates/yezi-core/src/installer_e2e_tests.rs`、两端安装位置测试 |
| R08 | 共享目录是便携根的直接子目录，或嵌套在独立便携应用内，仍能逐文件发现。目录含有自己的安装清单时保留仓库归属。 | `crates/yezi-scanner/src/tests.rs` |
| R09 | POSIX 不同大小写的目录不再被扫描去重或被规划为同一共享位置。保留 Windows 盘符、分隔符及大小写对照。 | `crates/yezi-scanner/src/tests.rs`、`crates/yezi-desktop/src/installer/plan_tests.rs` |
| R10 | 现有配置包含多个硬链接时跳过自动替换。临近发布新增硬链接也会被身份核验发现。 | `crates/yezi-net/src/config/template.rs` |
| R12 | 失效链接 ID 保留，普通来源批量导入不能顶替。前置校验和落库事务均检查，显式解除后允许重扫导入。 | `crates/yezi-core/src/services/self_managed_tests.rs` |
| R13 | 便携单文件取消管理后重导入，用户可重新确认绑定。未授权时不替换文件，绑定后不取得整个目录的管理权或移除权限。有清单的旧目录仍可按目录更新。 | `crates/yezi-core/src/installer_e2e_tests.rs`、`crates/yezi-desktop/src/installer/plan_tests.rs` |
| R14 | 设置和备份切换不再回填已绑定系统包的共享目录，SQLite 凭据、安装代次和关联保持一致。 | `crates/yezi-core/src/installer_e2e_tests.rs` |
| R15 | 归档、同秒修改和同 ID 重建后旧编辑器的保存与删除均拒绝。旧表补列、回填版本和创建触发器在同一写事务中，另测竞争与中途失败。 | `crates/yezi-db/src/custom_apps_tests.rs`、两端草稿和 demo 测试 |
| R16 | 迟到搜索和深链导航切走底页时，编辑器仍保留输入与关闭确认。 | `apps/tauri/src/views/PendingView.test.tsx` |
| R17 | 用旧快照执行增删时在事务内合并最新目录，备份恢复和另一个弹窗的改动都保留，旧请求缺少基线时拒绝覆盖。 | `crates/yezi-core/src/services/scanner.rs`、两端存储设置测试 |
| R18 | 换资产、同名不同内容和扫描导入均不能抢占待核验回执。旧版缺少资产信息且无法复核的记录在同一位置重试时单独归档，保留时间和原始内容。 | `crates/yezi-desktop/src/installer/external_check.rs`、`crates/yezi-core/src/installer_e2e_tests.rs` |
| R19 | GPUI 启动和盘点核实安装后使历史失效，覆盖旧盘点结果被更新一轮取代的情况。 | `apps/gpui/src/stores/app_store/library.rs` |
| R20 | 迟到的隐藏或收录刷新不能使已删除草稿重新显示。 | `apps/gpui/src/stores/app_store/library.rs` |
| R21 | 两端合并大小写等价的平台标识，保留未编辑的原始标识内容。 | `apps/tauri/src/views/PendingView.test.tsx`、`apps/gpui/src/views/pending/draft_model.rs` |
| R22 | 备份回读时保留 GPUI 未提交的目录输入，正常字段仍可刷新。 | `apps/gpui/src/views/settings/storage.rs` |
| R23 | 关窗、客户端更新安装与重启前等待设置队列，覆盖下载期间继续写入、原生安装器交接和关窗失败。 | `apps/tauri/src/useAppSettings.test.tsx`、`apps/tauri/src/components/ClientUpdateRow.test.tsx` |
| R24 | 未预设的第三方分类仍显示当前标题、正确数量与返回大厅的入口。 | `apps/tauri/src/views/CategoriesView.test.tsx`、`apps/gpui/src/views/categories/tests.rs` |
| R33 | 目标候选用尽时规划失败。Linux 发布代码在暂存前和切换前再检查占用。Windows 上验证 Linux 目标规划，未运行原生 Linux 发布。 | `crates/yezi-desktop/src/installer/plan_tests.rs`、`crates/yezi-desktop/src/installer/platform/linux.rs` |
| R34 | 离页取消尚未发出的预填操作。浏览器打开已派发时保留原条目的回填位置，防止迟到的剪贴板兜底与通知。 | `apps/tauri/src/views/PendingView.pr.test.tsx` |
| R35 | Windows 预览依据目录所需文件和子目录创建权限进行只读核验，不创建探测文件。 | `crates/yezi-desktop/src/installer/leftovers/files.rs` |
| R37 | Windows 直接用原文件访问控制创建暂存文件，隔离测试同时核验写入期间的暂存文件、发布后文件和一般文件的继承状态。 | `crates/yezi-net/src/config/template.rs` |

| R38 | Tauri 读取清空记录的偏好前或读取失败时隐藏旧历史。加载期间主动重开的条目在读取成功后可见，再次清空会取消旧的重开请求。 | `apps/tauri/src/services/uiPreferences.test.ts` |

## 最终检查

- Windows 本地隔离运行。测试所用配置、应用数据、临时文件和构建目录指向独立工作区，安装与升级使用临时数据库、模拟交接和本地测试服务。
- Tauri 前端全部 190 个测试文件、2,238 项用例通过，TypeScript 类型检查通过。Tauri Rust 端通过 `cargo check --tests`，默认及 `core-client-update` 两种构建的更新 IPC 测试各通过 1 项。
- Rust 七个包定向通过 439 项，分别为 catalog 40、core 76、db 61、desktop 167、model 6、net 78 和 scanner 11。另跑的 `tauri_upgrade_bridge` 5 项通过，覆盖旧库迁移、数据保留和通道隔离。GPUI 定向通过 50 项。
- 扩大测试时，备份恢复的单次写入断言曾失败。此前的版本触发器对新插入行多做了一次更新。现在直接在首次保存时生成版本，旧写入方缺少版本或状态发生变更时才由触发器补发。复跑时包含该备份断言和迁移失败回滚用例。
- 对改动的 Rust 文件运行 `rustfmt --check`，并用 `git diff --check` 核对提交内容。

## 升级影响与未验证范围

数据库版本从 15 升到 16。旧 Node 更新结果无法证明来源，即使看似合法的版本号也需要重新联网检查。升级不会删除已安装记录或其他安装方式的更新缓存。多硬链接配置文件跳过自动补全，以免断开用户维护的文件关联。

Rust 与 GPUI 运行的是定向回归集。没有在真实用户目录做扫描或安装，没有执行真实包管理器、系统安装器、重启或原生窗口交互。未在 Linux 或 macOS 原生环境运行。Rust 中另有两个标记为忽略的用例，需要特定的 Windows COFF 和 macOS 链接产物。Windows 文件权限验证限于临时目录中的访问控制和继承状态，未使用其他账户实际读取。
