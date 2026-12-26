# ui-redesign 相对 main 的整体审查

范围为 `git diff main...ui-redesign`，合并基点 `4344e744`，目标 `94f4be21`。非 vendor 部分变更 430 个文件。第三方 Windows 平台代码单独按 `git diff 28534a99 ui-redesign -- apps/gpui/vendor` 取差异，只审 6 个文件中项目改动的部分。`git log main..ui-redesign` 只用于判断意图，冲突以较晚说明为准。

## 受影响的功能

1. 便携版目录命名、旧安装识别、同名避让、安装位置预览与目录选择。
2. 共享目录、压缩包程序识别、单文件安装、原位升级、失败回滚和中断恢复。
3. 本地扫描、导入、符号链接与自行更新应用、我的应用、版本检查和批量更新。
4. 卸载、取消管理、残留清理、历史记录和注册表备份。
5. 用户配置自动补全、模板升级、路径设置、用户数据导入导出和旧备份。
6. 收录列表、新建与编辑草稿、提交审核、删除与退回、应用详情。
7. 精选推荐与最近浏览、分类、趋势、广场、搜索、平台筛选、收藏与关注。
8. 设置、侧栏、窗口启动与材质、缩放、布局、弹窗、菜单、键盘、滚动、复制和通知。
9. 两端命令与状态、演示构建、跨功能的延迟、失败、重试和重复操作。

## 结论与证据

**建议暂缓合并。** 共确认 34 项，其中高风险 7 项、中风险 19 项、低风险 8 项。另有 1 项需要确认产品规则。最先处理 F07、F01、F02，分别能让卸载删掉另一应用的文件、让更新用包里的另一个程序替换主程序、让启动补全覆盖刚保存的配置。

- 已确认包括 9 项用内存测试复现了关键行为，另 25 项由最终代码、可达分支、具体输入或回调顺序确认。每条写明验证到哪一层。涉及文件删除、程序启动及系统安装的后果均由代码推演。
- 对照基线只归入本次新增、扩大影响或由新入口和旧逻辑共同触发的问题。保留审查过程中分配的 F 编号，按后果严重程度排列。文件路径相对仓库根目录，行号均指向 `94f4be21`。
- Tauri 使用 TypeScript 编译器 API 做无输出检查，452 个输入文件，0 个诊断。用 jsdom 和模拟接口执行部分 React 组件、hook 及解析函数，用内存 SQLite 验证历史写入和清理顺序。未执行完整 Rust、Vitest 或桌面端端到端测试。
- 只写本报告。未运行安装器或桌面应用，未在真实用户目录安装、卸载或删除。未切换分支、提交或修改源码。

## 已确认

### 高风险 · 文件、配置或实际运行的程序可能出错（7 项）

#### F07　重新扫描会把另一仓库的便携文件纳入卸载范围

- **触发**　A 为 `acme/cli-motrix`，B 为 `acme-cli/motrix`。Windows 下把 A 的多文件包安装到默认便携目录，含 `motrix.exe`、DLL 和 YeZi 清单。确保没有更早被扫描命中的注册表项或快捷方式。对 A 仅取消管理。让可信目录库在这两个应用中只包含 B，且 B 的主程序标识为 `motrix.exe`，再扫描本地应用、按 B 导入并确认卸载 B。
- **后果**　B 会被登记成 YeZi 自有便携应用。确认卸载时删除的是 A 清单列出的文件及清单，且不留程序备份。未列入清单的个人文件会保留。A 仍有管理记录时另有冲突检查，所以取消管理或丢失记录是关键条件。
- **位置**　`crates/yezi-model/src/path_utils.rs:5-25`、`crates/yezi-scanner/src/custom_paths.rs:232-268`、`crates/yezi-scanner/src/matcher.rs:37,634-637,831-849,1283-1292,1390-1404`、`crates/yezi-scanner/src/paths.rs:149-155`、`apps/tauri/src/components/AppImportModal.tsx:84-107,153-156`、`apps/gpui/src/modals/app_import/model.rs:89-98,193-198`、`crates/yezi-core/src/services/scanner.rs:184-190,257-264,355-369`、`crates/yezi-desktop/src/installer/portable.rs:22-26`、`crates/yezi-desktop/src/installer/protected.rs:49-55,142-159,173-198,250-285,386-422`、`crates/yezi-desktop/src/installer/uninstall.rs:626-635,784-787`、`crates/yezi-desktop/src/installer/review.rs:211-226`
- **确认方法**　静态代入两个 ID，均得到 `acme-cli-motrix`。目录名命中即加 0.80 分，足以让两端默认勾选。两端按便携来源传入同一主程序。清单没有应用 ID，核对主程序在清单内也无法辨别 A 与 B。main 的无凭据删除只认完整 ID 哈希，本分支还接受重名的短目录。现有测试 `crates/yezi-core/src/installer_e2e_tests.rs:2308-2338` 覆盖了无凭据的清单删除及保留清单外文件，未覆盖两个 ID 冲突。此次只阅读该测试，未执行删除。

#### F01　单文件升级可能把辅助程序装到原主程序位置

- **触发**　先以单文件安装 Windows 版 `version-cli.exe`。新版 ZIP 同时放入两个能通过本机二进制校验的文件 `version-cli.exe` 和 `helper.exe`，随后更新。另一个例子是 `tool.exe` 依赖同包的 `version-core.dll`。
- **后果**　第一个包只剩 `helper.exe` 入选，它会替换原来的主程序。第二个包会漏装 DLL。两种情况都可能登记为更新成功，用户失去可用的旧版本。新装到共享目录也会选错。
- **位置**　`crates/yezi-desktop/src/installer/engine.rs:868-931`、`crates/yezi-desktop/src/installer/single_file.rs:426-454,489-505,569-589,664-689,835-853`、`crates/yezi-desktop/src/installer/single_file/program.rs:61-81,91-119,187-194,206-229`
- **确认方法**　静态对照 main 的多文件拒绝分支。两个非文档令 `archive_entry` 返回 `None`，新增的 `program::find` 在识别程序和库之前按 `version-` 等前缀跳过文件。只剩一个候选就返回，更新分支沿用旧路径。校验器对额外导入的库只记日志。

#### F02　启动补全可能用旧快照覆盖刚保存的用户配置

- **触发**　使用缺少新字段的旧 `yezi.toml`。启动时，在读取完成和临时文件替换之间由编辑器或同步工具保存另一份有效配置。对于符号链接，在这段时间把链接从 A 切换到另一个可写文件 B 也能触发。
- **后果**　编辑器刚写入的内容会丢失。切换链接的情形会用 A 的补全内容覆盖 B。只在确实需要补全或激活段头时触发。
- **位置**　`crates/yezi-core/src/runtime.rs:353`、`crates/yezi-net/src/config/template.rs:397-410,415-430`
- **确认方法**　按读、改、写顺序静态检查。解析比较的两份内容都来自第一次读取，写前重新解析链接并取权限，未核对文件身份或内容。`persist` 原子替换当前目标。main 遇到已存在的配置不会启动这条改写路径。

#### F15　更改共享目录会改变此前导入程序的更新权限

- **触发**　在普通目录 `D:\Local\mine` 放入 `tool.exe` 和无关的 `settings.json`，不含其他程序，也不在自定义或便携根下。把它设为共享目录，扫描并导入 tool。首次单文件绑定前把共享目录改到别处，再用含同名主程序和新附件的 ZIP 更新。导入另一台机器的路径设置也能改变该判断。
- **后果**　原共享目录被当成该程序独占，首次更新跳过单文件绑定确认，能替换主程序并把新附件铺入原共享目录。已存在的同名附件会被拒绝。已有单文件凭据的安装不属此例。
- **位置**　`crates/yezi-core/src/services/scanner.rs:265-272,314-331`、`crates/yezi-core/src/userdata/mod.rs:17-25`、`docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md:39`、`crates/yezi-desktop/src/installer/tools.rs:238-285,391-397`、`crates/yezi-desktop/src/installer/plan.rs:120-132,790-801,1288-1310`、`crates/yezi-desktop/src/installer/engine.rs:588-609,1349-1381`、`crates/yezi-desktop/src/installer/inplace.rs:502-505,525-539,559-566`
- **确认方法**　反向推演 `crates/yezi-core/src/installer_e2e_tests.rs:1539-1601` 的目录条件。普通共享来源没有写入单文件身份。改设置后 `settings.json` 使“只有一个文件”不成立，却不会触发“其他可执行文件”保护，最终策略为目录覆盖。此处假定用户仍把原目录作为多个程序共用的位置。

#### F08　重名避让安装后，启动兜底可能打开另一份程序

- **触发**　在 Windows 默认便携根目录中，先使 `acme-cli-motrix` 已被另一份 `motrix.exe` 占用。安装 `acme-cli/motrix` 落到 `acme-cli-motrix-2`，让这份程序暂时不可用，列表刷新前点击启动。假定没有更早命中的注册表、常用软件目录或快捷方式。
- **后果**　用户点击的是第二份，实际启动第一份。走扫描器命中分支时还会尝试回填错误路径。这里不要求先取消管理。
- **位置**　`crates/yezi-desktop/src/installer/paths.rs:20-29`、`crates/yezi-scanner/src/paths.rs:149-155`、`crates/yezi-scanner/src/executable.rs:648-656`、`crates/yezi-desktop/src/installer/managed.rs:1304-1316,1367-1381,1444-1473,1477-1490`
- **确认方法**　将冲突路径代入两个启动兜底分支。二者都先查未带编号的短目录，未将命中项与原安装凭据核对。main 在这两处只查完整 ID 哈希。

#### F34　自行更新链接被隐藏后，过期的启动请求可能打开另一份程序

- **触发**　导入自行更新链接，目录库里有同一应用。随后在默认便携目录放入可被同名匹配的另一份程序。让链接暂时消失，后台盘点已把它列为缺失，但界面仍保留旧行或启动请求已经发出。此时让启动请求到达核心。
- **后果**　本应拒绝的启动请求会查注册表、快捷方式或默认便携目录，可能启动另一份安装。该路径要求核心已隐藏原记录，和链接仍存在时接受了不合规目标的情形不同。
- **位置**　`apps/tauri/src-tauri/src/commands.rs:1080-1081`、`apps/gpui/src/stores/app_store/install.rs:196-204`、`crates/yezi-core/src/services/installer_query.rs:104-112,143-149`、`crates/yezi-db/src/apps.rs:89-99`、`crates/yezi-desktop/src/installer/managed.rs:935-945,1304-1323,1368-1381,1399-1414`、`crates/yezi-scanner/src/executable.rs:623-657`、`docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md:57-60`
- **确认方法**　按 `crates/yezi-core/src/services/self_managed_tests.rs:131-144` 的失效窗口推演。隐藏后 `get_installed_app` 返回空，自行更新专用分支无法命中。后面防止按名称查找的原始记录检查只拦部分系统包，Windows 普通链接直接回落到目录库查询。未执行任何程序。

#### F03　自行更新链接换成不允许的目标后仍可从旧记录启动

- **触发**　从共享目录导入指向合规程序的链接，之后让同一链接改指能执行的系统目录程序，或将链接替换为另一个同名普通程序。刷新“我的应用”，再点启动。
- **后果**　重新扫描会排除的目标仍可通过旧记录启动，界面还可能保留原版本和“自行更新”标记。还会开放原本不可用的手动版本探测，用户点击后能以 `--version` 运行替换后的文件。这两条路径都需要明确操作。
- **位置**　`crates/yezi-scanner/src/linked.rs:18-35,48-59`、`crates/yezi-desktop/src/installer/managed.rs:106-131,660-668,756-764,935-952,1123-1149,1247-1252,1316-1322`、`crates/yezi-desktop/src/installer/version_probe.rs:129-165,209-218,313-325`、`apps/tauri/src/views/InstalledView/InstalledItemActions.tsx:160-166,281-295`、`apps/gpui/src/views/installed/installed_row.rs:125,624-654`
- **确认方法**　对照扫描、盘点和启动三条路径。盘点先按文件存在性保留该项，把 `resolve` 的拒绝与没有版本等同处理。新增启动分支只调用 `is_file`，随后直接交给启动函数。以原先能识别版本、路径在普通本地目录的 `tool.exe` 为例，拒绝解析后 `Auto` 变为 `Manual`，探测只复核记录路径。未执行目标程序。

### 中风险 · 安装、升级或业务状态出错（19 项）

#### F33　重新导入带编号的便携安装后，原位更新失效

- **触发**　Windows 便携根下的 `acme-motrix` 仅有旧配置。安装 `acme/motrix` 的多文件 ZIP，实际目录为 `acme-motrix-2`。取消管理后重新扫描，选择按主程序标识匹配到的 `motrix.exe` 便携来源，导入并用 ZIP 更新。设无其他系统安装、无卸载器。
- **后果**　即使原有程序及 YeZi 清单完整，导入也会降成 `system_import`。更新规划却仍按 YeZi 便携目录处理，随后读不到绑定凭据，拒绝更新。未丢失原管理记录的正常升级不受这一条影响。
- **位置**　`crates/yezi-desktop/src/installer/paths.rs:20-29,67-81`、`crates/yezi-scanner/src/paths.rs:149-164`、`apps/tauri/src/components/AppImportModal.tsx:84-103`、`apps/gpui/src/modals/app_import/model.rs:89-98`、`crates/yezi-core/src/services/scanner.rs:172-193,265-272,355-369`、`crates/yezi-desktop/src/installer/plan.rs:629-635,773-788,1339-1349`、`crates/yezi-desktop/src/installer/engine.rs:963-976`、`crates/yezi-desktop/src/installer/protected.rs:132-136,206-208,386-399`
- **确认方法**　对照同一条 `-2` 路径在三处的归属判断。`placement_dirs` 包含编号，`id_bound_dirs` 和 `receiptless_root` 只含未编号的名称及旧哈希。`crates/yezi-desktop/src/installer/tests.rs:317-348` 只分别验证选址和持有凭据时的识别。这里也不能单靠放宽名称匹配授予删除权限，见 F07。

#### F32　共享目录路径含 `yezi-apps` 时，导入的普通程序可能无法首次更新

- **触发**　Windows 上将共享目录设为 `D:\Local\yezi-apps\mine`，便携根设在别处。扫描其中独立的 `tool.exe` 并导入，确保没有系统安装记录、卸载器或 YeZi 清单。用 ZIP 包更新。
- **后果**　单文件核对入口消失，更新按已有便携目录处理，随后因缺少安装凭据与清单而失败。改设置前就会发生，和更换共享目录后的问题不同。
- **位置**　`crates/yezi-scanner/src/custom_paths.rs:383-409`、`crates/yezi-desktop/src/installer/plan.rs:629-648,773-800,1317-1349`、`crates/yezi-desktop/src/installer/tools.rs:258-265,391-397`、`crates/yezi-desktop/src/installer/engine.rs:519-545,963-976`、`crates/yezi-desktop/src/installer/protected.rs:132-136,206-208`、`docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md:39`
- **确认方法**　静态代入路径。旧便携目录启发式先匹配任意 `/yezi-apps/` 子目录，新增的共享目录判定排在其后，无法生效。`standalone_candidate` 排除该布局，`Files::current` 也无法取得清单。

#### F19　收录中的草稿仍能打开，旧编辑器可以改写已收录内容

- **触发**　选一条能正常收录的草稿，点击“收录进本地”，延迟回执并点击同一行名称打开编辑器。待收录完成后，清空简介或协议并按“保存”。
- **后果**　不符合收录条件的内容被写入本地库，状态仍是已收录，后续提交可能被校验拒绝。两端都可触发。
- **位置**　`apps/tauri/src/views/pending/PendingRow.tsx:84-94,110-112,145`、`apps/tauri/src/views/PendingView.tsx:155-175,306-340`、`apps/tauri/src/views/pending/PendingDraftDialog.tsx:109-128`、`apps/gpui/src/views/pending/entry_row.rs:81,170-195`、`apps/gpui/src/views/pending/mod.rs:240-245,267-276`、`apps/gpui/src/views/pending/draft_dialog.rs:180-188,440-465`、`crates/yezi-catalog/src/github/catalog_service/sync.rs:329-338`、`crates/yezi-db/src/custom_apps.rs:147-153,281-293,329-333`
- **确认方法**　按先点行尾、后点行名的顺序推演。忙碌状态只禁用行尾动作。编辑器持有旧快照，保存执行宽松校验，`DraftWrite::Edit` 只核对记录存在。冲突更新只改载荷和时间，保留已收录状态。

#### F25　Tauri 连续修改共享目录时，显示路径可能和实际写入路径不同

- **触发**　原设置为 `D:/initial`，快速输入 `D:/a` 再输入 `D:/ab`。让第二次保存先落库，第一次稍后落库。另一次测试让两次写入都失败。
- **后果**　乱序时输入框仍显示 `D:/ab`，后续扫描、安装或备份读取的却是 `D:/a`。两次全失败时数据库仍为初值，输入框回退到从未保存过的 `D:/a`。
- **位置**　`apps/tauri/src/views/SettingsView/sections/StorageSection.tsx:19-28,94-99`、`apps/tauri/src/useAppSettings.ts:203-220`、`apps/tauri/src-tauri/src/commands.rs:1600-1607`、`crates/yezi-core/src/services/settings.rs:224-233`、`apps/gpui/src/stores/app_store/settings.rs:39-53`
- **确认方法**　在 jsdom 运行本分支的 `useAppSettings`，以可控 Promise 模拟两次写入，实测得到上述两组不同值。新增共享目录逐键提交，序号只控制前端回执。Tauri 桥分发独立阻塞任务，GPUI 按设置键排队。

#### F04　最近浏览数量填负数会使整份外部配置失效

- **触发**　在用户 `yezi.toml` 中设置 `[limits]` 下 `recent_view_display_limit = -1`，同时设置 `[catalog]` 下 `default_source_url = ""` 关闭官方源。确保安装目录没有更高优先级配置，然后重启。
- **后果**　整个文件被跳过，已关闭的官方源等其他有效覆盖项也回到内置值。文件本身仍在。
- **位置**　`config/yezi.toml:86-87,104-106`、`crates/yezi-net/src/config/schema.rs:214-216`、`crates/yezi-net/src/config/override_guard.rs:88-89,152-165,311-317`、`crates/yezi-net/src/config/mod.rs:169-200`
- **确认方法**　静态跟踪负数的反序列化。新增字段类型为 `usize`，`serde_json::from_value` 先失败，执行不到 1～30 的逐项回退。main 对这个未知键会跳过，其他有效设置仍生效。

#### F16　编号用尽时，单文件便携安装仍会进入已有用户目录

- **触发**　让 `owner-repo` 内已有用户的 `settings.ini`，并占用 `owner-repo-2` 到 `owner-repo-9`。通过便携方式安装一个文件名尚未被占用的单程序。
- **后果**　程序被放进已有配置的首个目录。用户原文件可能被新程序读取，便携隔离失效。没有确认 YeZi 会直接改写该配置。
- **位置**　`crates/yezi-desktop/src/installer/paths.rs:20-29,39-40`、`crates/yezi-desktop/src/installer/engine.rs:885-898,931-933,970-981`、`crates/yezi-desktop/src/installer/single_file.rs:64-91,695-708,778-799,835-841`、`crates/yezi-desktop/src/installer/tests.rs:310-331`
- **确认方法**　沿新测试里的九个名称都被占用这一场景继续追踪。选址函数回到第一个目录，多文件路径会检查 `vacant`，单文件提前返回，检查目录和同名文件时并不要求目录为空。

#### F09　扫描后失效的链接会被当成普通应用导入

- **触发**　在 Windows 共享目录扫描到“自行更新”的程序链接。保持导入弹窗打开，让目标暂时不存在，再确认导入。随后让目标恢复并刷新列表。
- **后果**　导入保留普通 `system_import` 记录。恢复后不再按自行更新类型屏蔽更新检查和相关操作。尚无证据说明此路径能直接覆盖链接本体。
- **位置**　`apps/tauri/src/components/AppImportModal.tsx:80-103`、`apps/gpui/src/modals/app_import/model.rs:78-120`、`crates/yezi-core/src/services/scanner.rs:265-272,314-331,355-369,449-501`、`crates/yezi-desktop/src/installer/coordination.rs:237-255`
- **确认方法**　两端均未把已展示的链接身份作为导入前提。事务前先构造普通记录，`resolve` 失败只会跳过标记。修订检查从点击导入时才取基线，覆盖不到之前发生的变化。

#### F10　无扩展名的中文程序名可能令单文件安装任务 panic

- **触发**　Linux 上安装一个根目录仅含合规 ELF 程序 `工具` 的 ZIP，选择共享目录或便携版。
- **后果**　在根据仓库名回退前就发生字符串切片错误，安装任务无法完成。
- **位置**　`crates/yezi-desktop/src/installer/single_file.rs:15-42,569-589,664-671,690-697`、`crates/yezi-desktop/src/installer/single_file/program.rs:137-154`、`crates/yezi-model/src/path_utils.rs:190-201`、`crates/yezi-desktop/src/installer/engine.rs:931`
- **确认方法**　`工具` 的 UTF-8 字节边界是 0、3、6。检查 `.exe` 使用 `base[6-4..]`，从第 2 字节截取必然越过字符边界。main 的默认新装在调用前已拒绝非 ASCII，另选文件名也不走这条路径。

#### F11　macOS 应用包的安装位置预览与实际落点不符

- **触发**　在 macOS 详情中明确选中 `Foo.app.zip`，查看两种放置方式。选默认便携版，或改选一个父目录后确认。
- **后果**　预览显示将新建 `owner-repo` 子目录。实际安装使用系统或用户 Applications 目录，手选父目录时直接放入该目录。共享目录也会被列为可选，之后才被拒绝。
- **位置**　`apps/tauri/src/components/AppDetailModal/index.tsx:427,527,560-566`、`apps/gpui/src/utils/app_helper.rs:53-57,77-88`、`apps/gpui/src/modals/app_detail/install_actions.rs:848`、`crates/yezi-desktop/src/installer/paths.rs:34-45`、`crates/yezi-desktop/src/installer/plan.rs:866-874,1433-1453`、`crates/yezi-desktop/src/installer/engine.rs:899-901`
- **确认方法**　从两端的 `portable_zip` 分类追踪。预览只接收应用 ID、位置类型与目录，没有资产信息。规划器对 `.app.zip` 和显式应用包 tarball 单独走 `MacAppBundleSwap`，未采用预览路径。

#### F13　“全部更新”确认清单没有约束实际目标版本

- **触发**　检查更新得到 v2，打开清单并确认。让上游在检查后、该项实际轮到前发布 v3，且新包具备可验证的校验值。
- **后果**　用户确认的是 v2，队列可能直接安装 v3，中间无需重新确认版本。
- **位置**　`apps/tauri/src/views/InstalledView.tsx:334-342,399-407`、`apps/tauri/src/app/hooks/useUpdatesState.ts:300-316`、`apps/gpui/src/views/installed/update_all.rs:99-107,126-134`、`apps/gpui/src/stores/app_store/install/queue.rs:296-301,349-377`、`crates/yezi-desktop/src/installer/download.rs:220-228,264`、`crates/yezi-desktop/src/installer/engine.rs:663-672,905-914`
- **确认方法**　两端清单展示 `latest_version`，进入队列时舍弃版本。自动选包重新拉取详情并按新版本登记。既有自动更新策略与本次新增的逐项版本确认没有衔接。

#### F17　便携版登记成功后中断会漏记历史，单文件恢复还会漏掉原版本号

- **触发**　从 v1 更新到 v2，在安装记录事务提交后、引擎返回前退出进程，再启动。目录包可对应仓库夹具的 `after-commit` 断点，单文件对应 `committed` 状态。
- **后果**　目录包已切换为 v2，却没有这一条更新活动。单文件恢复能写操作记录，但无法显示 v1 → v2。此处缺的是操作历史。
- **位置**　`crates/yezi-desktop/src/installer/engine.rs:328-332,1257-1299`、`crates/yezi-desktop/src/installer/publication.rs:22,418-425`、`crates/yezi-db/src/lifecycle.rs:187-193,210-220`、`crates/yezi-desktop/src/installer/single_file.rs:816-818,845-853`、`crates/yezi-desktop/src/installer/startup.rs:41-49,243-262`
- **确认方法**　静态对照提交与恢复状态机。新活动在外层成功返回后另写，目录操作此时已是 `published`，两条恢复查询均不选。单文件快照保存了 `previous`，恢复行却固定填写 `previous_version: None`。

#### F20　并发提交两条 Issue 只保留一个回填窗口

- **触发**　对已收录的 A、B 依次点击“提交 Issue”，让两次预填请求都在途，随后让 A、B 依次成功打开浏览器页面。
- **后果**　应用内只留下 A 的回填框，B 没有对应窗口。如果用户将刚打开的 B 链接贴回，A 会被错误标记为已提交。后一步需要用户粘贴并确认。
- **位置**　`apps/tauri/src/views/pending/PendingRow.tsx:74-94,145-147`、`apps/tauri/src/views/PendingView.tsx:107-110,179-188`、`apps/tauri/src/views/pending/submitPrefillFlow.ts:119-124`、`apps/gpui/src/views/pending/mod.rs:207-214,234-237,314-355`、`crates/yezi-db/src/custom_apps.rs:200-208,350-357`
- **确认方法**　静态排列两个回调。改版后按行控制忙碌状态，打开浏览器之后才检查是否已有弹窗。第二个弹窗请求不会入队，后端校验链接格式时也未核对 Issue 对应应用。没有向外部提交内容。

#### F21　仓库资料拉取期间目录同步可产生同 ID 的活跃草稿

- **触发**　按地址新建一个尚未收录的仓库，延迟资料或图标返回。让官方清单同步先收录这个 ID，随后放行请求。
- **后果**　创建结果仍是成功，目录里已有同 ID 的应用，收录页又出现一份活跃草稿。
- **位置**　`crates/yezi-core/src/services/catalog_draft.rs:93-124`、`crates/yezi-catalog/src/github/catalog_service/sources.rs:228-241`、`crates/yezi-catalog/src/github/catalog_service/sync.rs:329-344,419-437`、`crates/yezi-db/src/custom_apps.rs:294-313`
- **确认方法**　新入口只在联网前查询 `is_cataloged`。同步事务只能归档当时存在的本地行，随后 `MoveIn` 的事务仅查 `custom_apps`，不再核对官方清单。

#### F27　GPUI 两行同时操作时，较早的全量快照能盖掉后一行的成功结果

- **触发**　在草稿列表同时操作两行。让 A 收录成功并读完草稿列表，延迟随后获取目录的任务。此时删除 B 并等其回执应用，最后让 A 的回执到达。
- **后果**　B 已从数据库删除却在界面重新出现。后续点开或再提交会操作过期记录，直到下次完整刷新。
- **位置**　`apps/gpui/src/stores/app_store/library.rs:16-24,438-477,623-668`、`apps/gpui/src/app_runtime.rs:260-278`、`apps/gpui/src/views/pending/mod.rs:207-214`
- **确认方法**　跟踪两份回执各自先读列表再等待目录的顺序。互斥集合按 ID 隔离，`commit_receipt` 在接收时递增普通刷新序号，却不比较两份写回执的先后，成功时直接替换全部条目。

#### F28　Tauri 删除或退回成功后若列表刷新失败，仍展示可重复操作的旧行

- **触发**　在收录列表删除草稿，或将本地收录退回，令写入成功但随后 `listCustomApps` 失败。
- **后果**　页面提示操作成功，旧条目及动作却保留，用户可以对不存在的草稿再次操作。GPUI 会先按单条回执修正列表并提示刷新失败。
- **位置**　`apps/tauri/src/views/PendingView.tsx:192-235`、`apps/tauri/src/app/hooks/useCustomApps.ts:47-59,102-110,136-154`、`apps/gpui/src/stores/app_store/library.rs:448-472,641-667`
- **确认方法**　用 jsdom 运行 `useCustomApps`，首次读取一条，模拟删除成功、第二次读抛错。底层模拟记录为 `[]`，hook 仍含该条，操作返回 `undefined`。Tauri 旧辅助函数吞掉刷新错误，改版后的行操作和 GPUI 新回执处理形成差异。

#### F12　目录校验尚未完成时，两端就能确认安装

- **触发**　选择一个最终会被拒绝的共享目录，延迟目录预览的返回，选择器关闭后立即确认。
- **后果**　弹窗先消失并派发请求，之后核心才拒绝。用户看不到该选项旁的错误，必须重新打开弹窗。便携版还有一个独立表现，预览无条件返回成功，即使所选根路径实际是普通文件。
- **位置**　`apps/tauri/src/components/AppDetailModal/InstallLocation.tsx:37-48,62-71,97-98`、`apps/gpui/src/modals/install_location.rs:132-158,188-208,225-248`、`crates/yezi-desktop/src/installer/paths.rs:34-45`、`crates/yezi-desktop/src/installer/engine.rs:450-463`、`docs/adr/0040-neutral-flat-interface.md:147-151`
- **确认方法**　在 jsdom 中运行 Tauri 的 `InstallLocation`，让初始预览保持未完成，切到共享并点击确认。实测 `disabled` 为 `false`，安装回调收到 `[undefined, 'shared']`。手选目录和 GPUI 通过静态检查确认。Tauri 清除 `error`，GPUI 将 `preview` 置为 `None`，两个按钮都只检查选择器和现成错误。便携分支对 `fresh_app_dir` 直接包 `Ok`。

#### F26　GPUI 保存共享目录失败后输入框仍显示失败值

- **触发**　原目录为 A，选择 B，模拟持久化失败。等错误提示出现后仍留在设置页查看该输入框，再打开安装位置预览。
- **后果**　设置行仍显示 B，核心和安装预览继续用 A。用户无法从当前输入框确定生效的目录。
- **位置**　`apps/gpui/src/views/settings/storage.rs:134-176,195-203,246-254`、`apps/gpui/src/stores/app_store/settings.rs:14-16,55-80,115-130`、`crates/yezi-core/src/services/installer_install.rs:153-162`
- **确认方法**　静态追踪目录选择器先写 `InputState`，随后只取得入队结果。异步失败会恢复 store，但该输入框只在创建、手选和导入设置完成时同步，普通 store 观察器只刷新历史。单次失败时 Tauri 会把受控输入框回退。

#### F24　GPUI 的 README 会漏掉百分比宽度图片后的段末正文

- **触发**　打开含 `<p align="center"><img src="https://example.com/logo.png" width="40%">仅支持 Linux</p>` 的 README，让图片成功加载。
- **后果**　GPUI 只显示图片，同段最后的“仅支持 Linux”消失。含说明、限制条件的正文会被漏读。
- **位置**　`apps/gpui/src/components/markdown_html.rs:164-191,209-234`、`apps/gpui/src/components/markdown_view.rs:1098-1125`
- **确认方法**　按标签序列逐步代入新解析器。去掉外层闭合标签后循环只有 `img`，只检查标签前的文本。`caption_start` 仍等于闭合标签起点，截取为空且图片行成功匹配。main 对最后一段尚有尾部文本解析。

#### F30　Unix 共享目录中同前缀、不同后缀的命令会被合并

- **触发**　在 Linux 共享目录放入两个独立、有执行权限且能匹配目录库的命令，例如 `python3.11`、`python3.12`。扫描本地应用。
- **后果**　一个候选在匹配前就被丢弃，另一个显示成 `python3`。不同用途的 `foo.alpha` 与 `foo.beta` 也有相同问题。
- **位置**　`crates/yezi-scanner/src/custom_paths.rs:76-107,396-409,458-499`、`docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md:29-32`
- **确认方法**　静态代入 `file_stem`。新共享来源复用按 Windows 启动文件名去重的逻辑，把最后的点及其后缀去掉后再按小写键去重。两个文件优先级相等，只保留先遇到的一个。

### 低风险 · 记录、反馈与测试覆盖受影响（8 项）

#### F05　重试官方安装程序会覆盖上次失败或取消记录

- **触发**　让官方安装程序启动后取消或返回失败，保持已装记录不变，再为同一应用运行官方安装程序。
- **后果**　第一次尝试从“记录与备份”消失。重新运行不同包也会覆盖，用户无法追溯前一次的结果。
- **位置**　`crates/yezi-desktop/src/installer/external_check.rs:90-95,112-135,168-192,673-692`、`crates/yezi-db/src/apps.rs:162-165`、`crates/yezi-db/src/installer_v12.sql:33-51`、`docs/guides/uninstall.md:49-52`
- **确认方法**　旧有待核对机制以应用 ID 和安装修订号做键。取消或失败不改修订号，新增历史功能仍直接复用这条记录。把仓库的表定义和写入 SQL 放进内存 SQLite，用相同键依次写入取消、失败、待核对，每步查询均只剩最后一条。

#### F06　历史维护会优先删掉同秒中较新的安装记录

- **触发**　让两条已完成且无备份的安装记录处在 500 条保留窗口边界，创建时间相同且后写的随机 ID 字典序较小。重启触发维护。
- **后果**　原列表第 500 条被删除，而第 501 条反而保留。只影响历史记录，不会删除应用或备份文件。
- **位置**　`crates/yezi-db/src/lifecycle.rs:131-138,225,276-292`、`crates/yezi-desktop/src/installer/activity.rs:70-88`
- **确认方法**　在内存 SQLite 中直接提取并执行本分支分页与清理 SQL，把窗口缩至 2。先写入同秒的 `z-older`、`a-newer`，另有一条时间更晚的记录。分页按 `rowid` 显示 `a-newer` 在窗口内，清理按 `id` 却留下 `z-older`。

#### F14　Tauri 展开的“记录与备份”在后台安装结束后仍显示旧内容

- **触发**　开始较慢的安装或更新，完成前打开设置并展开记录第一页。等待任务成功，不切换页面。
- **后果**　GPUI 自动加载新记录，Tauri 仍显示旧列表或“暂无记录”，需要手动刷新或重新展开。
- **位置**　`apps/tauri/src/views/SettingsView/sections/StorageSection.tsx:139`、`apps/tauri/src/views/SettingsView/sections/UninstallHistoryRow.tsx:26-65,185-204`、`apps/gpui/src/stores/app_store/install/queue.rs:800-812`、`apps/gpui/src/views/settings/storage.rs:147-150`、`apps/gpui/src/views/settings/uninstall_history.rs:72-75,127`
- **确认方法**　穷举 Tauri 行组件内的刷新调用，只有展开、翻页、手动刷新和备份操作。GPUI 结束任务时递增历史修订号，已展开的面板订阅并重读。

#### F18　Linux 的中断恢复回归测试仍假定首次安装没有历史

- **触发**　Linux 运行 `real_process_exits_survive_at_each_boundary_and_blocked_rollback_retries`。第一个场景先成功安装 v1，再让 v2 在 `before-switch` 中断并恢复。
- **后果**　即使回滚完全正确，历史至少含 v1 的安装行，`history.is_empty()` 断言也会失败。该用例无法继续验证后续中断点。
- **位置**　`crates/yezi-desktop/src/installer/publication_engine_tests.rs:47-58,189-208,284-307`、`crates/yezi-desktop/src/installer/engine.rs:243-251,328-332,2306-2308`、`crates/yezi-desktop/src/installer/activity.rs:70-88`、`crates/yezi-db/src/lifecycle.rs:131-139`
- **确认方法**　静态断言核对。测试用真实引擎登记 v1，重开同一个数据库，最后查询全部种类且没有扣除基线。此结论是由正常写入路径推出的，未在当前 Windows 环境运行 Linux 测试。

#### F22　未写完整的平台标识符不会触发关闭提醒

- **触发**　在已有草稿的标识符末尾另起一行，只输入 `linux` 或 `windows:tool.exe`，其余内容保持不动，再首次按 Esc 或关闭。
- **后果**　两端会直接关闭并丢弃这行输入。一起修改其他字段再保存时，该行也被静默过滤。
- **位置**　`apps/tauri/src/views/pending/draftModel.ts:71-82`、`apps/tauri/src/views/pending/usePendingDraftEditor.ts:55,72-76`、`apps/tauri/src/views/pending/PendingDraftDialog.tsx:155-162`、`apps/gpui/src/views/pending/draft_model.rs:407-422`、`apps/gpui/src/views/pending/draft_dialog.rs:327-330,352-356,382-383,517-531`、`docs/adr/0040-neutral-flat-interface.md:87`
- **确认方法**　两端新增的关闭保护均比较解析后的对象。没有等号的行不会进入该对象，所以编辑前后相等。在 jsdom 运行 Tauri 的 `usePendingDraftEditor`，实测文本仍为 `windows:tool.exe` 时 `dirty` 为 `false`。GPUI 同一路径为静态核对。

#### F23　手动新建时 Tauri 丢失仓库原始大小写

- **触发**　在新建框粘贴 `https://github.com/Acme/MyTool`，切换“手动填写”，直接使用预填的作者和仓库名保存。
- **后果**　Tauri 显示并保存 `acme/mytool`，GPUI 保留 `Acme/MyTool`。差异影响表单及后续提交载荷里的原始字段，规范化 ID 本身相同。
- **位置**　`apps/tauri/src/views/pending/PendingRepoDialog.tsx:111`、`apps/tauri/src/services/normalizeId.ts:84-93,166-169`、`apps/tauri/src/views/PendingView.tsx:322-326`、`apps/gpui/src/views/pending/repo_dialog.rs:123-129`、`apps/gpui/src/views/pending/tests.rs:423-426`
- **确认方法**　在内存中执行 Tauri 的 `parseGithubRepo`，返回 `acme` 和 `mytool`。对照 GPUI 的解析调用和测试断言。Tauri 把小写的规范化坐标同时用于显示字段，GPUI 用 `parse_github_repo` 返回的原始作者与仓库名。

#### F29　Tauri 启动配置晚到会把新浏览记录从精选页覆盖掉

- **触发**　启动时让最近浏览先返回 `[旧]`，延迟 `getRuntimeConfig`。在这期间查看一个应用并让详情刷新最近浏览为 `[新, 旧]`，最后返回配置。
- **后果**　精选页退回 `[旧]`，刚查看的应用暂时消失。数据库记录仍在，再触发刷新可恢复。
- **位置**　`apps/tauri/src/app/hooks/useAppSubscriptions.ts:180-191`、`apps/tauri/src/app/hooks/useDetailCacheSync.ts:252-260,644-646`、`apps/tauri/src/app/selectorsCatalog.ts:201-210`
- **确认方法**　在 jsdom 运行启动订阅，模拟配置延迟，并在同一状态槽注入详情刷新结果。实际观察到 `[new, old]` 被覆盖成 `[old]`。新增 `Promise.all` 同时开始读取，延迟的是旧快照的提交。

#### F35　演示版的安装预览忽略目录设置，便携安装结果又与预览不符

- **触发**　仅在演示处理器层，把 `shared_dir` 和 `portable_dir` 设为 `D:/mine` 和 `D:/portable`，对 `acme/tool` 的 `tool.zip` 分别预览并模拟两种安装，均不另选目录。
- **后果**　预览始终取演示用户的默认路径。便携版预览以 `yezi-apps\acme-tool` 结尾，模拟记录却落到 `C:\Program Files\Tool`。此问题影响演示接口及基于它的验证。当前演示详情只提供 MSI、DMG 和 AppImage，未从默认演示页面重现 ZIP 安装。
- **位置**　`apps/tauri/src/demo/handlers/installer.ts:114-119,138-159,210-219,272-275`、`apps/tauri/src/demo/handlers/catalog.ts:199-204`、`apps/tauri/src/demo/fixtures.ts:112-140,158`、`crates/yezi-core/src/services/installer_install.rs:147-163`
- **确认方法**　在内存运行真实的 `handleDemoLifecycle` 与 `handleInstallApp`，替换演示存储、计时和事件依赖，比较返回的路径。桌面核心会读取用户设置。未写入任何程序文件。

## 疑似问题

### 中风险 · 管理记录被替换的规则需确认（1 项）

#### F31　自行更新链接临时消失时，同 ID 新装会取代原管理记录

- **触发**　已导入自行更新应用，其更新器正切换链接或目标暂不可用。此时刷新到列表隐藏该项，再由详情发起同 ID 的全新便携安装，等新装登记成功后恢复链接。
- **后果**　新装绕过自行更新保护，原链接与本体虽仍在磁盘，YeZi 对该 ID 改为管理新装版本，原关联不会自动恢复。更新模式本身仍会被拒绝。
- **位置**　`crates/yezi-desktop/src/installer/managed.rs:74-82,935-945`、`crates/yezi-db/src/apps.rs:89-99`、`crates/yezi-desktop/src/installer/engine.rs:394-409,885-898,927-932`、`crates/yezi-desktop/src/installer/single_file.rs:782-790,845-851`、`crates/yezi-core/src/services/self_managed_tests.rs:114-144`、`docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md:57-60`
- **确认方法**　静态连接已有用例的两个阶段。链接消失后 `get_installed_app` 隐藏记录，`get_managed_record` 仍能读取它。新增拒绝逻辑只查前者，后者只用于开启 `replaces_missing` 等标记。新装登记会删除旧行后重建。**尚待确认**　ADR-0033 要求拒绝安装。引擎又允许用新装修复缺失记录，现有测试没有约定链接暂时失效时哪条规则优先。已核实分支行为，是否应允许用户主动替换这类记录仍有疑问。

## 跨功能复核

| 联动 | 检查结果 |
| --- | --- |
| 目录命名 → 扫描 → 导入 → 启动、更新、卸载 | 短目录名碰撞时，扫描置信度会被当成归属依据，见 F07、F08。保留 A 的管理记录时，卸载有另一记录占用目录的保护。丢失记录后，仅有清单不足以区分这两个 ID。反过来，避让编号能带着凭据继续用，重新导入却会丢失更新能力，见 F33。 |
| 设置或导入旧数据 → 扫描 → 首次更新 | 同一文件在共享目录设置变更前后可能被规划成不同类型，见 F15。共享目录与旧便携目录规则重叠时见 F32。保存失败或写入乱序会使用户看到的目录与核心使用的目录不同，见 F25、F26。 |
| 自行更新 → 盘点 → 启动与版本操作 | 分别代入扫描后断链、链接改指、盘点隐藏后旧操作到达，以及链接重新出现，见 F09、F03、F34、疑似 F31。正常链接有更新检查和缓存过滤，也有卸载拒绝分支。 |
| 选包 → 预览 → 批量更新或重试 → 恢复 → 历史 | 分别检查选择器关闭、目录预览晚到、上游换版、用户取消、安装提交后中断、重新启动和重试，见 F01、F05、F11～F14、F17、F18。未见把普通安装历史误当成可恢复的注册表备份。 |
| 收录草稿 → 目录同步、提交、删除 → 双端刷新 | 分开检查同一行、不同 ID 以及同步任务先完成的顺序，见 F19～F21、F27、F28。F19、F21 影响持久化，F27、F28 的直接影响是界面仍显示过期数据。 |
| 启动读取 → 最近浏览 → 详情与平台筛选 | 先筛选再截取的正常顺序两端一致。配置晚到可能修改 Tauri 已经更新的列表，见 F29。 |

## 功能覆盖清单

“已查”表示审过最终差异和相关调用路径。表内“未发现”仅表示此次检查没有确认新的功能问题。原生平台、硬件输入和视觉效果均未实机验证。

| 功能 | 状态 | 结果或边界 |
| --- | --- | --- |
| 便携版命名、重名避让、旧哈希目录和早期仓库名目录 | 已查 | F07、F08、F16、F33。保留原有效凭据的旧安装仍有兼容路径。 |
| 详情新装、默认目录、一次性改目录、预览和确认 | 已查 | F11、F12、F16。两端分别检查了弹窗与请求构造。 |
| 共享目录、裸程序、ZIP 与 tarball 识别、单文件原位替换 | 已查 | F01、F10、F15、F32。共享新装对已经存在的同名文件有拒绝逻辑。 |
| 下载、校验、未验证包二次确认、取消和重试 | 已查 | F05、F13。两端会保留明确选择的放置类型及目录，未发现本次改动绕过校验。 |
| 原位升级、切换、回滚、进程中断和重启恢复 | 已查 | F17、F18。未在 Linux 进程中实际注入中断。 |
| 官方安装程序和待核对结果，Windows 应用包、DEB、RPM、AppImage、macOS 应用包、Node 包管理器 | 已查涉及的分支 | F05、F11、F17。未实际调用系统安装工具。 |
| 本地扫描、内置便携源、共享源、自定义目录、去重、切换来源、导入 | 已查 | F07、F09、F15、F30、F32、F33。 |
| 自行更新链接、版本读取、手改和探测、隐藏和再次出现 | 已查 | F03、F09、F34、疑似 F31。 |
| 我的应用、启动、打开路径、工具选项、更新检查、缓存、跳过、锁定、隐藏、全部更新 | 已查 | F03、F08、F13、F34。 |
| 卸载、取消管理、确认、残留扫描与清理 | 已查 | F07。正常取消管理只移除记录，风险发生在后续重新归属。 |
| 记录分页、旧记录解析、安装与更新记录、重试和保留窗口 | 已查 | F05、F06、F14、F17、F18。 |
| 旧注册表备份、恢复、删除、批量清空 | 已查 | 新字段可缺省，保留备份有单独权限判断和清理排除条件。未发现旧备份因新增操作类型而失效。未接触真实注册表。 |
| 用户配置缺失、旧文件迁移、激活段头、补全、只读与链接、配置项回退 | 已查 | F02、F04。没有发现普通合法旧值被补全逻辑直接重写的路径。 |
| 设置页、外观、网络、镜像、收录源、规则、下载和安装路径 | 已查 | F15、F25、F26、F32。 |
| 用户数据导入导出、旧版 JSON、收藏、关注、设置白名单、草稿恢复 | 已查 | 旧版 `version: 1` 仍可读。已装清单并入导出，导入时按设计忽略机器相关记录。路径设置的联动见 F15。 |
| 收录列表、标签、移入、新建、联网补全、手动填写、编辑、校验与关闭提醒 | 已查 | F19、F21～F23、F27。 |
| 本地收录、提交 Issue、回填链接、归档、退回、删除、刷新 | 已查 | F19～F21、F27、F28。未实际打开或提交外部 Issue。 |
| 精选推荐、兴趣卡片、最近浏览、平台筛选、详情缓存 | 已查 | F04、F29。 |
| 详情、README、内嵌 HTML、图片、发布包和更新日志 | 已查 | F11、F12、F24。 |
| 分类、最新、趋势、广场及讨论、搜索、收藏和关注页面 | 已查 | 未发现本次改动引入的独立功能问题。 |
| 侧栏导航、折叠与拖宽，页面缩放、卡片列数、弹窗尺寸、计数和双语文案 | 已查 | 未发现独立功能问题。中英文键集合一致，未做逐像素布局验证。 |
| 菜单、浮层、焦点、Tab、Esc、复制反馈、通知堆叠和计时 | 已查 | 草稿关闭见 F22，并发弹窗见 F20。未验证原生剪贴板失败或读屏效果。 |
| 窗口标题栏、材质、边框、命中测试、Windows 滚轮、动画 | 已查项目改动 | vendor 只读指定差异中的说明、事件、平台接入、滚轮与窗口改动。未实测不同 Windows 版本、DPI 或鼠标硬件。 |
| Core 门面、Tauri 命令和参数、GPUI 请求与回执、演示处理器 | 已查 | 两端行为差异见 F14、F23、F25～F29，演示接口见 F35。 |
| 编译配置、测试改动和回归断言 | 已查 | Tauri 无输出类型检查通过。F18 为静态确认的 Linux 测试冲突，未跑全套构建与测试。 |
