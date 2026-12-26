# ui-redesign 分支独立审查报告 v3

- 审查日期：2026-12-26
- 审查对象：`ui-redesign` @ `a59bd36f`，对比 `main`（merge-base `4344e744`）
- 第三方源码范围：`git diff 28534a99 ui-redesign -- apps/gpui/vendor`
- 方式：7 个子代理分模块独立审查，主代理逐条打开代码核对，关键问题在 `ui-redesign` 与 `main` 上用同一测试对照。审查期间没有阅读本目录下的历史报告与核实记录，问题编号也与它们无关。

## 结论

没有发现会丢失、误删或损坏用户文件和数据的问题，但现在不建议合并。

仍存在的问题：合并阻断 1 个，中风险 7 个，低风险 20 个。建议合并前至少修掉 B1、M1、M2、M3、M5，其中 B1、M1、M3、M5 都由 `b8c37fa9` 引入。

| 编号 | 严重程度 | 问题 | 性质 |
|---|---|---|---|
| B1 | 合并阻断 | CI 的 clippy 必然失败 | `b8c37fa9` 引入 |
| M1 | 中 | 官方安装程序没核实成功后，该应用被永久锁住 | 回归，`b8c37fa9` |
| M2 | 中 | 约 4 KB 的嵌套折叠块让 GPUI 进程栈溢出退出 | 回归 |
| M3 | 中 | 详情页装不了带安装器签名的「便携」EXE | 回归，`b8c37fa9` |
| M4 | 中 | GPUI 折叠块和表格里的引用式链接显示成原文 | 回归 |
| M5 | 中 | 已提交的收录条目看过详情后删不掉 | 回归，`b8c37fa9` |
| M6 | 中 | GPUI 设置里输到一半的目录会被保存 | 两端不一致 |
| M7 | 中 | 安装没成功时把名称相近的其他程序登记成该应用 | main 已有 |
| L1–L15 | 低 | 见第三节 | 本分支引入 |
| L16–L20 | 低 | 见第四节 | main 已有 |

「依据」一栏的含义：**测试对照**指同一测试在两个分支上结果不同；**测试复现**指在本分支上复现；**静态推演**指只读代码得出，没有运行证据。

---

## 一、合并阻断

### B1　CI 的 Rust 检查必然失败

- **触发**：用当前 stable（1.100，CI 使用 `dtolnay/rust-toolchain@stable`）运行 `.github/scripts/check-rust.sh` 里的 `cargo clippy --all-targets -- -D warnings`。
- **后果**：4 处报错，都在测试代码里，检查直接失败。
- **位置**：
  - `explicit_auto_deref`：[external_check.rs:807](../../crates/yezi-desktop/src/installer/external_check.rs#L807)、[external_check.rs:892](../../crates/yezi-desktop/src/installer/external_check.rs#L892)、[external_check.rs:893](../../crates/yezi-desktop/src/installer/external_check.rs#L893)
  - `needless_borrows_for_generic_args`：[installer_e2e_tests.rs:5564](../../crates/yezi-core/src/installer_e2e_tests.rs#L5564)
- **依据**：实跑。同一工具链、同一命令下 main 零报错；两个壳（`yezi-gpui`、`yezi-tauri`）也没有报错。

---

## 二、中风险

### M1　官方安装程序没核实成功后，该应用被永久锁住

- **性质**：回归，`b8c37fa9` 引入，影响 main 用户升级。
- **触发**（任一）：
  1. 官方安装向导开着时 YeZi 被关闭、崩溃或断电，之后重新安装。
  2. 安装程序正常退出，但 YeZi 没找到程序。之后安装新版本、改装便携版，或从「导入应用」导入。
  3. main 的数据库里留有带 `asset` 的未核实凭据，然后升级到本分支。
- **后果**：
  - 每次都报「尚未核实」，安装程序根本没有启动。情形 1 下连同一个安装包也不再启动。
  - 应用从导入扫描结果中消失，手动导入也被拒绝。
  - 没有安装记录的应用没有出口：凭据的 `can_delete` 恒为 false，启动维护不清理未决凭据，「取消管理」返回 `false`。
  - 界面却提示「可重新检查或重新安装」。
  - 已登记的应用可以先取消管理再导入来绕过。
- **位置**：
  - 其他安装方式一律拒绝：[external_check.rs:103](../../crates/yezi-desktop/src/installer/external_check.rs#L103)
  - 版本、资产或摘要不同就返回错误，未观察到退出则只核对不启动：[external_check.rs:155](../../crates/yezi-desktop/src/installer/external_check.rs#L155)、[external_check.rs:169](../../crates/yezi-desktop/src/installer/external_check.rs#L169)
  - 调用处：[engine.rs:681](../../crates/yezi-desktop/src/installer/engine.rs#L681)、[engine.rs:924](../../crates/yezi-desktop/src/installer/engine.rs#L924)
  - 导入过滤与拒绝：[scanner.rs:224](../../crates/yezi-core/src/services/scanner.rs#L224)、[scanner.rs:483](../../crates/yezi-core/src/services/scanner.rs#L483)、[scanner.rs:612](../../crates/yezi-core/src/services/scanner.rs#L612)
- **依据**：测试对照。主代理与两个子代理各自独立写测试复现，安装器均为桩：

  | 后续操作 | ui-redesign | main |
  |---|---|---|
  | 中断后重装同一安装包 | 拒绝，安装器未启动 | 启动 |
  | 正常退出但没找到程序，再装同一安装包 | 启动 | 启动 |
  | 安装新版本 | 拒绝，安装器未启动 | 启动 |
  | 改装同仓库的便携 zip | 拒绝 | 安装成功 |
  | 从「导入应用」导入 | 拒绝 | 成功 |

  把 main 实际写出的凭据放进本分支的数据库，安装和导入都返回 `InstallNeedsVerification`，取消管理返回 `Ok(false)`。
- **反证**：安装包带产品名等元数据、且用户在 YeZi 外装好同一版本时，能自动核对解锁；装成更新的版本则匹配不上。
- **测试盲区**：`lifecycle_guard_asset_switch_preserves_pending_evidence`（[external_check.rs:770](../../crates/yezi-desktop/src/installer/external_check.rs#L770)）把「换资产被拒」当成预期，所以测试全绿。
- **修复方向**：恢复 main 的规则。用户新发起的安装取代旧的未核实凭据（归档为历史），只有同一安装包正在等重启时才只做核对。

### M2　约 4 KB 的嵌套折叠块让 GPUI 进程栈溢出退出

- **性质**：回归，来自本分支新增的折叠块渲染。
- **触发**：README、更新日志或广场讨论的正文、评论里嵌套约 150 层 `<details open>`（每层后空一行），用户打开该页面。
- **后果**：主线程栈溢出，进程直接退出且无法捕获，进行中的下载和安装一起中断，再次打开还会崩。内容由他人提供，一条评论就能影响所有打开该讨论的 GPUI 用户。
- **位置**：[markdown_view.rs:1127](../../apps/gpui/src/components/markdown_view.rs#L1127) 的 `render_details`，[markdown_view.rs:1185](../../apps/gpui/src/components/markdown_view.rs#L1185) 每层再嵌一个完整的 Markdown 视图，没有深度限制。
- **依据**：测试对照，线程栈 8 MiB，与 `apps/gpui/build.rs` 给主线程设的一致。

  | 嵌套层数 | ui-redesign | main |
  |---|---|---|
  | 80 | 正常 | — |
  | 100 | 正常 | 正常 |
  | 150 | 栈溢出 | — |
  | 300 | 栈溢出 | 正常 |
  | 1000 | — | 正常 |

  复现输入：`"<details open>\n\n".repeat(150) + "deep\n\n" + "</details>\n\n".repeat(150)`。
- **限制**：没有测正式 release 包。
- **修复方向**：给嵌套层数设上限，超出后按纯文本或不可折叠的块显示。

### M3　详情页装不了带安装器签名的「便携」EXE

- **性质**：回归，`b8c37fa9` 引入。
- **触发**：
  1. 资产名含 `portable`（如 `Tool-1.0.0-portable.exe`），或 Windows EXE 与同族 Unix 单文件同名而被归为便携。
  2. 文件本身带 NSIS、自解压等安装器签名。
  3. 在详情页点安装，在位置弹窗里确认。
- **后果**：下载完成后必报「安装位置已变化，请重新选择安装位置」，重选多少次都一样，提示也不是真实原因。
- **位置**：
  - 校验：[engine.rs:56](../../crates/yezi-desktop/src/installer/engine.rs#L56)、[engine.rs:909](../../crates/yezi-desktop/src/installer/engine.rs#L909)
  - 下载后按签名改判为外部安装器：[plan.rs:1138](../../crates/yezi-desktop/src/installer/plan.rs#L1138)
  - 按名称归为便携：[single.rs:264](../../crates/yezi-assets/src/single.rs#L264)、[context.rs:324](../../crates/yezi-assets/src/context.rs#L324)
  - 弹窗入口：[index.tsx:560](../../apps/tauri/src/components/AppDetailModal/index.tsx#L560)、[mod.rs:539](../../apps/gpui/src/modals/app_detail/mod.rs#L539)
- **原因**：弹窗按资产名认定为便携并传入预期目录；改判为外部安装器后没有目标目录，`check_destination(None)` 必然与预期不等。
- **依据**：测试复现。带预期目录时两次都失败且安装器未启动，不带预期目录时正常启动。两端所有便携类资产的新装都走这个弹窗。
- **限制**：用的是合成 PE 文件，没有用真实发布包验证。
- **修复方向**：计划改判为外部安装器时跳过目录比对，或告知用户「这是安装程序，位置由它决定」并继续。

### M4　GPUI 折叠块和表格里的引用式链接显示成原文

- **性质**：回归，来自本分支新增的 README 规范化。
- **触发**：在 `<details>` 或跨空行的 `<table>` 里写引用式链接，定义放在文末：

  ```markdown
  <details>
  <summary>A</summary>

  See [the guide][g].

  </details>

  [g]: https://example.com/guide
  ```
- **后果**：显示 `See [the guide][g].`，点不了；引用式图片不显示。定义写在块内时，块外的引用失效。块内有脚注时，该块不再能折叠。
- **位置**：[markdown_html.rs:461](../../apps/gpui/src/components/markdown_html.rs#L461) 的 `join_html` 把区域单独转成 HTML，看不到文档其余部分的定义。
- **依据**：测试对照。本分支输出 `<p>See [the guide][g].</p>`，main 保留原文交给视图整篇解析。Tauri 也是整篇解析（读代码），两端不一致。
- **修复方向**：转换区域前先收集全文的引用与脚注定义一并传入，或有引用时不转换该区域。

### M5　已提交的收录条目看过详情后删不掉

- **性质**：回归，`b8c37fa9` 引入的 `version_token` 造成。
- **触发**：
  1. 收录页「提交」标签里点开一个条目的详情。
  2. 联网刷新后 star、fork 或版本有变化。
  3. 关闭详情，点「删除」并确认。
- **后果**：一直提示「条目已变更，请刷新后重试」。失败后两端都不重拉列表，收录页也没有刷新入口，所以每次带的都是旧令牌。要等目录同步或重启，或者先「退回本地」再「退回草稿」后删除。GPUI 英文界面下这句提示仍是中文。
- **位置**：
  - 详情回写：[detail_repo.rs:57](../../crates/yezi-catalog/src/repositories/detail_repo.rs#L57)、[custom_apps.rs:662](../../crates/yezi-db/src/custom_apps.rs#L662)
  - 触发器换新令牌：[schema.rs:512](../../crates/yezi-db/src/schema.rs#L512)
  - 按旧令牌删除：[custom_apps.rs:361](../../crates/yezi-db/src/custom_apps.rs#L361)
  - 失败不重拉：[useCustomApps.ts:136](../../apps/tauri/src/app/hooks/useCustomApps.ts#L136)、[library.rs:68](../../apps/gpui/src/stores/app_store/library.rs#L68)、[library.rs:715](../../apps/gpui/src/stores/app_store/library.rs#L715)
- **依据**：测试对照。同一数据库用例在 main 能删除，在本分支返回 false；GPUI 界面测试和 vitest 各连删 3 次都失败。
- **修复方向**：后台回写详情时不换令牌（只在用户可编辑内容变化时换），并在令牌过期时重拉列表。

### M6　GPUI 设置里输到一半的目录会被保存

- **性质**：两端不一致。`b8c37fa9` 只修了 Tauri。
- **触发**：在下载、便携版或共享目录的输入框里改到一半，点右侧文件夹按钮后取消；或按 Esc 后点别处。
- **后果**：半截路径写进设置，后续下载或安装会落到那里。共享目录还会把半截路径当作旧目录处理，直接放在其中的导入程序会被记上错误来源（这一步是静态推演）。
- **位置**：[storage.rs:208](../../apps/gpui/src/views/settings/storage.rs#L208) 失焦或回车就保存；[storage.rs:279](../../apps/gpui/src/views/settings/storage.rs#L279) 打开选择器时不清草稿。对照 Tauri 的 `picking` 守卫与 Esc 处理：[StorageSection.tsx:21](../../apps/tauri/src/views/SettingsView/sections/StorageSection.tsx#L21)。
- **依据**：测试复现，并有正向对照（直接失焦到别处应当保存，结果正确）。

### M7　安装没成功时，把名称相近的其他程序登记成该应用

- **性质**：main 已有。
- **触发**：安装程序返回 0 但没装出可识别的程序，本机另有一个程序的显示名包含该应用名或仓库名（3 个字符以上按子串匹配）。
- **后果**：列表显示「已安装」，版本和路径都是别的程序的，点「打开」会启动它。卸载被二次核对拦住，没有误删。
- **位置**：[external_check.rs:501](../../crates/yezi-desktop/src/installer/external_check.rs#L501) 除 MSIX 外不排除安装前就存在的程序；子串匹配在 [external_identity.rs:206](../../crates/yezi-desktop/src/installer/external_identity.rs#L206)。
- **依据**：测试复现，两个分支结果相同。
- **修复方向**：按名称查找时也排除安装前基线里已有的程序。

---

## 三、低风险：本分支引入

### L1　便携清单损坏后不能更新、卸载（回归，`b2c353d8`）

- **触发**：`.yezi-manifest.json` 被截断或清空，例如写入后断电（[portable.rs:871](../../crates/yezi-desktop/src/installer/portable.rs#L871) 没有落盘同步）。
- **后果**：更新和卸载直接报 `EOF while parsing …`；启动走同一检查，应当同样失败（静态推演）。手动删掉清单可以恢复，程序和用户数据不受损。
- **位置**：[protected.rs:145](../../crates/yezi-desktop/src/installer/protected.rs#L145)、[protected.rs:438](../../crates/yezi-desktop/src/installer/protected.rs#L438)。
- **依据**：测试对照。main 明确「清单损坏时退回安装凭据记录的文件」，更新与卸载正常。

### L2　换过共享目录后，旧目录里的程序在本次运行中无法导入

- **触发**：旧共享目录同时是自定义扫描路径，把共享目录改成别处，重新扫描并勾选旧目录里的程序导入。
- **后果**：整批导入失败，提示「重新扫描」但重扫无效，要重启或取消勾选。
- **位置**：[scanner.rs:676](../../crates/yezi-core/src/services/scanner.rs#L676)。记住旧目录的三处只增不减：[scanner.rs:108](../../crates/yezi-core/src/services/scanner.rs#L108)、[settings.rs:258](../../crates/yezi-core/src/services/settings.rs#L258)、[history.rs:236](../../crates/yezi-core/src/services/history.rs#L236)。
- **依据**：测试复现。

### L3　附加清单里有的应用不能再新建草稿投给官方（回归，`bc99b246`）

- **触发**：应用只在用户配置的附加清单里，不在官方清单里，用户在收录页新建并保存。
- **后果**：保存被拒，只能先移除附加源。ADR-0009 写明附加源不能代替官方转正草稿，与此不符。如果是有意限制，以作者意图为准。
- **位置**：[custom_apps.rs:318](../../crates/yezi-db/src/custom_apps.rs#L318)、[catalog_draft.rs:114](../../crates/yezi-core/src/services/catalog_draft.rs#L114)，两处都不区分清单来源。
- **依据**：测试对照。main 保存成功。

### L4　应用已在目录里时，保存失败的提示不对

- **触发**：手动新建一个目录里已有的应用。
- **后果**：Tauri 误报「已存在相同 ID」，但收录页里找不到该条目；GPUI 露出内部前缀 `draft-id-conflict:`。
- **位置**：[error.rs:41](../../crates/yezi-db/src/error.rs#L41)、[PendingDraftDialog.tsx:120](../../apps/tauri/src/views/pending/PendingDraftDialog.tsx#L120)、[library.rs:444](../../apps/gpui/src/stores/app_store/library.rs#L444)、[library.rs:574](../../apps/gpui/src/stores/app_store/library.rs#L574)。
- **依据**：错误原文由测试确认，界面分支为静态推演。

### L5　填已改名仓库的旧地址会建出重复草稿

- **触发**：在「从仓库新建」里填旧地址，而新名字已在目录里。
- **后果**：草稿用旧 ID，之后可能重复提交给官方。
- **位置**：[catalog_draft.rs:133](../../crates/yezi-core/src/services/catalog_draft.rs#L133) 起的 `fetch_repo`，没有使用 GitHub 返回的新名字。
- **依据**：测试复现（模拟 301 跳转）。

### L6　两个实例同时做升级后的首次启动

- **触发**：升级后首次启动要补全 `yezi.toml`，两个实例几乎同时启动。Tauri 端没有单实例保护。
- **后果**（概率极低）：
  - 配置被空模板顶替，原文只留在 `.yezi-config-*/previous`，界面没有提示。
  - 或另一实例读取时碰到文件锁，本次运行忽略用户的全部配置，重启后恢复。
- **位置**：[template.rs:596](../../crates/yezi-net/src/config/template.rs#L596)（持锁阻止读取）、[template.rs:613](../../crates/yezi-net/src/config/template.rs#L613)（替换前已释放锁）、[template.rs:704](../../crates/yezi-net/src/config/template.rs#L704)（替换空窗）、[template.rs:373](../../crates/yezi-net/src/config/template.rs#L373)（缺失就新建）、[mod.rs:169](../../crates/yezi-net/src/config/mod.rs#L169)（读取失败回退默认值）。
- **依据**：配置被顶替在压力测试中 1500 轮出现 2 次，真实双进程 200 对没有出现；忽略配置在真实双进程 400 次启动中出现 1 次。

### L7　配置注释里的半开区间让文件每次启动都变长

- **触发**：在注释掉的字段行后写 `取值 [1, 100)` 这类括号不配对的说明，然后多次启动。
- **后果**：同段后面的注释字段每次启动都被再追加一份，每次约 445 字节。设置值不变，也不丢行。
- **位置**：[template.rs:137](../../crates/yezi-net/src/config/template.rs#L137)、[template.rs:167](../../crates/yezi-net/src/config/template.rs#L167)。
- **依据**：测试复现。

### L8　部分文件属性或编码下，首次补全不完整

- **触发**：`yezi.toml` 没有「存档」属性，或 main 生成的模板被另存为带 BOM 的 UTF-8，然后升级。
- **后果**：前者首次启动跳过补全，第二次正常；后者开头仍保留过时的使用说明。用户内容不受影响。
- **位置**：[template.rs:664](../../crates/yezi-net/src/config/template.rs#L664)、[template.rs:293](../../crates/yezi-net/src/config/template.rs#L293)。
- **依据**：测试复现。

### L9　GPUI：列表里的代码块被拆空（回归）

- **触发**：列表项里缩进 4 格以上的围栏代码块，内含跨空行的 `<div>`。
- **后果**：`<div>` 被挪到行首，代码块变空，读者看不到要复制的代码。
- **位置**：[markdown_html.rs:513](../../apps/gpui/src/components/markdown_html.rs#L513) 的 `isolate_unpaired_divs`；[markdown_view.rs:401](../../apps/gpui/src/components/markdown_view.rs#L401) 只认缩进 3 格以内的围栏。
- **依据**：测试对照。

### L10　GPUI：折叠块和表格内的部分格式丢失（回归）

- **触发**：在 `<details>` 或跨空行的 `<table>` 里写任务清单、缩进代码，或不从 1 开始的有序列表。
- **后果**：勾选状态不显示，多行命令并成一行，编号重新从 1 开始。
- **位置**：[markdown_html.rs:468](../../apps/gpui/src/components/markdown_html.rs#L468)，以及 gpui-base 的 HTML 解析不处理 `<input>` 和 `start`。
- **依据**：改写后的输出由测试确认，显示结果按库源码推出。main 保留原文。

### L11　GPUI：README 规范化在界面线程同步执行

- **触发**：打开超大或恶意构造的 README。
- **后果**：界面冻结。实测 289 KB 的大表格约 0.56 秒，690 KB 的极端嵌套约 6.9 秒。结果有缓存，普通 README 无感。
- **位置**：[markdown_html.rs:727](../../apps/gpui/src/components/markdown_html.rs#L727)、[markdown_html.rs:665](../../apps/gpui/src/components/markdown_html.rs#L665)，同步入口 [markdown_view.rs:864](../../apps/gpui/src/components/markdown_view.rs#L864)。
- **依据**：实测。

### L12　Win10 上窗口尺寸可能越来越小

- **触发**：最大化 GPUI 窗口期间系统设置发生变更（如任务栏或工作区变化），再还原并关闭。
- **后果**：保存的尺寸比实际小约 15 像素，下次启动变小，可累积。
- **位置**：[events.rs:1339](../../apps/gpui/vendor/gpui_platform_windows/src/events.rs#L1339)、[events.rs:957](../../apps/gpui/vendor/gpui_platform_windows/src/events.rs#L957) 在最大化状态下更新边框值；保存在 [window.rs:81](../../apps/gpui/src/window.rs#L81)。
- **依据**：本机 Win10 19045 实测，1280×860 读成约 1265×845。不发该消息时尺寸完全正确。

### L13　GPUI（Windows）：提示条可能不再自动消失

- **触发**：指针停在提示条上，快速移出窗口或被其他窗口盖住。
- **后果**：所有提示条的计时一直暂停，直到指针回到窗口。
- **位置**：[toast.rs:345](../../apps/gpui/src/components/toast.rs#L345)；[events.rs:400](../../apps/gpui/vendor/gpui_platform_windows/src/events.rs#L400) 离开窗口时不派发 `MouseExited`。
- **依据**：静态推演。

### L14　Tauri：网页进程崩溃或卡死时窗口关不掉（回归，`b8c37fa9`）

- **触发**：WebView 渲染进程崩溃或脚本卡死后，按 Alt+F4 或从任务栏关闭。
- **后果**：只能结束进程。main 上由系统直接关闭。
- **位置**：[desktop.ts:63](../../apps/tauri/src/services/desktop.ts#L63)、[useAppSettings.ts:53](../../apps/tauri/src/useAppSettings.ts#L53)，等待设置写完时没有时限；Tauri 只要有脚本监听关窗事件就会阻止原生关闭。
- **依据**：没有时限由测试确认，渲染进程崩溃的触发为静态推演。

### L15　单文件便携应用的新版本带了运行库时，提示有误导

- **触发**：便携安装只含 `tool.exe` 的包，新版本多出 `lib.dll`，点更新。
- **后果**：更新失败，提示「不能只把程序放进共享目录，请改用便携版」，但用户装的就是便携版。只能卸载后重装。main 上同样更新失败，只是文案不同。
- **位置**：[program.rs:97](../../crates/yezi-desktop/src/installer/single_file/program.rs#L97)。
- **依据**：测试对照。

---

## 四、低风险：main 已有

### L16　Linux：程序在 `/var/home` 或 `/opt` 下时，装得上但卸不掉

- **触发**：主目录在 `/var/home/<用户>` 的系统上装到默认共享目录，或把目录设为自己可写的 `/opt/...`。
- **后果**：卸载报「非独立程序，请使用原安装器或包管理器」，只能从列表移除后手动删文件。共享目录默认为 `~/.local/bin` 后影响面变大。
- **位置**：安装放行 [single_file.rs:44](../../crates/yezi-desktop/src/installer/single_file.rs#L44)、[scan_dirs.rs:75](../../crates/yezi-model/src/scan_dirs.rs#L75)；卸载拒绝 [tools.rs:91](../../crates/yezi-desktop/src/installer/tools.rs#L91)。
- **依据**：静态推演。

### L17　GPUI：HTML 链接地址里的 `$名称` 被吃掉

- **触发**：README 写 `<a href="https://e.com/$HOME/x">`。
- **后果**：打开的是 `https://e.com//x`。
- **位置**：[markdown_view.rs:738](../../apps/gpui/src/components/markdown_view.rs#L738)，把 URL 当成正则替换模板。
- **依据**：测试复现，两个分支相同。

### L18　GPUI：三处反馈缺失

| 触发 | 后果 | 位置 |
|---|---|---|
| 详情页「打开文件夹」失败 | 没有任何提示，下载列表和 Tauri 都会提示 | [install_actions.rs:655](../../apps/gpui/src/modals/app_detail/install_actions.rs#L655) |
| 清理旧备份后查看记录 | 显示「待核对」而不是「备份已删除」 | [uninstall_history.rs:53](../../apps/gpui/src/views/settings/uninstall_history.rs#L53) |
| 规则弹窗里改隐藏后立刻关闭 | 数据已保存，列表不刷新 | [mod.rs:284](../../apps/gpui/src/modals/rules_manager/mod.rs#L284) |

依据均为静态推演。

### L19　GPUI：目录输入框没失焦就关窗，修改丢失

- **触发**：在设置里改完目录，光标还在输入框里就直接关闭窗口。
- **后果**：修改没有保存。Tauri 在 `b8c37fa9` 已补上关窗前保存，现在两端不一致。
- **位置**：[window.rs:118](../../apps/gpui/src/window.rs#L118)。
- **依据**：静态推演。

### L20　收录草稿两端处理不一致

| 触发 | 后果 | 位置 |
|---|---|---|
| GPUI 保存时版本或分类名为空、平台名大写 | 不补 `v0.1.0`、不回退分类名、不转小写，Tauri 都会处理 | [draft_dialog.rs:108](../../apps/gpui/src/views/pending/draft_dialog.rs#L108)，对照 [usePendingDraftEditor.ts:36](../../apps/tauri/src/views/pending/usePendingDraftEditor.ts#L36) |
| Tauri「复制为新草稿」后直接保存 | 保留了原仓库，必然提示 ID 重复；GPUI 会清空仓库 | [PendingView.tsx:256](../../apps/tauri/src/views/PendingView.tsx#L256)，对照 [draft_model.rs:370](../../apps/gpui/src/views/pending/draft_model.rs#L370) |
| Tauri 编辑并保存草稿 | `alternatives` 丢失，GPUI 会保留 | [custom.ts:157](../../apps/tauri/src/services/custom.ts#L157) |

依据均为静态推演。

---

## 五、已核实修好的历史问题

| 提交 | 已修好的内容 | 依据 |
|---|---|---|
| `52661638` | 三种旧便携目录仍能更新和卸载并保留用户文件；换共享目录后旧导入保留来源；自行更新的程序不提供更新、卸载和手改版本 | 测试 |
| `bc99b246` | 安装位置弹窗不接受迟到结果；设置按顺序写入，失败回滚；批量更新绑定已确认版本；带百分比宽度的图片后正文不再丢失 | 测试加代码 |
| `7ef35e06` | 重试保留失败和取消记录；旧读取不覆盖新的最近浏览 | 测试 |
| `6ca70e00` | 链接失效的自行更新程序不会被新装或导入顶替 | 测试 |
| `b2c353d8` | 清单归属冲突时拒绝启动、更新和卸载；共享导入由核心按磁盘判定来源；配置替换保留属性、ACL 和备用数据流 | 测试加代码 |
| `b8c37fa9` | 数据库 v15→v16；扫描目录并发修改合并；npm 精确版本确认；失效链接可取消管理 | 测试加代码 |
| `a59bd36f` | 安装核实与历史同一事务；语言回滚；侧栏宽度；复制提示；菜单键盘导航；两端设置搜索 | 测试加代码 |

修复不完整或带来新问题的：

| 提交 | 对应问题 |
|---|---|
| `bc99b246` | L3 |
| `b2c353d8` | L1 |
| `b8c37fa9` | B1、M1、M3、M5、M6（漏修 GPUI）、L14 |

---

## 六、待确认疑点

- **uv 启动壳**：Windows 上 `uv tool install` 会在 `~/.local/bin` 放普通 `.exe`，扫描可能把它当独立程序，用户确认更新后被覆盖。缺真实样本。
- **Unix 配置补全**：替换 `yezi.toml` 后只恢复权限位，扩展属性、POSIX ACL 和属组可能丢失。缺 Linux、macOS 实测。
- **配置恢复目录**：补全中途崩溃会留下 `.yezi-config-*`，没看到清理代码。
- **macOS 按 Cmd+Q**：可能不经过关窗事件，从而绕过 Tauri 的「退出前写完设置」。缺真机证据。
- **归档条目**：官方目录若移除了已转正的应用，归档条目既不能删也不能用同 ID 重建。不确定是否真会发生。
- **发布包许可**：NOTICE 已写第三方许可，但安装包似乎只带 LICENSE，需核对实际产物。
- **历史上限**：`docs/guides/uninstall.md` 说超过 500 条会清理，但已完成的官方安装记录没有清理分支。只影响记录数量。

---

## 七、功能覆盖清单

| 功能 | 覆盖情况 |
|---|---|
| 便携与共享目录安装、更新、卸载、位置预览 | 通读加测试；共享目录与便携目录重叠的 4 种位置已实测，只动自己的程序 |
| 从压缩包识别程序、外部安装器凭据、安装与更新历史 | 通读加测试，安装器和下载均为桩 |
| 扫描、导入、自行更新链接、残留清理、Node 全局包 | 通读或对照 main，加测试 |
| `yezi.toml` 补全、数据库迁移、备份导入导出、设置 | 通读加约 4000 份随机编辑样本；用 main 代码生成 v15 库，8 个连接并发升级，数据逐表一致 |
| 收录页全流程 | 两端通读加测试 |
| Tauri 各页面、弹窗、IPC、文案、窗口 | 逐项对照 main；中英文 1363 个文案 key 一致 |
| GPUI 各页面、状态、队列、焦点、Markdown | 大部分通读；详情页后半、广场投稿和部分账号设置只看了部分 |
| vendor 补丁（缩放、黑线、滚轮平滑） | 通读，加 Win10 私有桌面原生测试 |
| 发布与崩溃恢复、原位替换、下载服务 | 相对 main 没有改动，没有重新审查 |

**原有功能**：除上面标为回归的条目外，没有发现功能丢失。以下是有意移除或合并：安装到共享目录时自填文件名、单独的「导出应用列表」、收录卡片预览、检查更新时的「已检查 N/M」。

### 测试与检查结果

| 检查 | 结果 |
|---|---|
| `yezi-core` / `yezi-catalog` / `yezi-desktop` | 310 / 545 / 348 通过 |
| `yezi-net` / `yezi-db` / `yezi-scanner` | 179 / 154 / 90 通过 |
| `yezi-model` / `yezi-recommend` / `yezi-assets` / 架构守卫 / 升级桥 | 56 / 32 / 25 / 24 / 5 通过 |
| `yezi-gpui` | 587 通过，6 忽略 |
| `yezi-tauri` | 全部通过 |
| Tauri 前端 vitest | 2254 通过；机器高负载时有几条会偶发超时 |
| `cargo fmt`、`tsc`、`xtask` 测试 | 通过 |
| `cargo clippy -D warnings` | **失败**，见 B1 |
| Linux 交叉类型检查（核心库与 `yezi-gpui`，含测试） | 通过；GPUI 使用了系统库桩 |

### 缺失的测试用例

- 未核实凭据存在时换版本、换安装方式、导入，以及 main 凭据升级（M1）。
- 深层嵌套的 README 内容（M2）。
- 位置弹窗确认后，便携 EXE 被改判为安装器（M3）。
- 详情刷新后再删除收录条目、令牌过期后重试（M5）。
- GPUI 目录输入框点浏览后取消、按 Esc 后失焦（M6）。
- 清单损坏但安装凭据完好（L1）。

---

## 八、未验证事项

- macOS 完全没有编译或运行。
- Linux 只做了类型检查，deb、rpm、AppImage 流程没有实跑。
- 没有启动真实应用或真实安装程序；Win11 材质、多显示器缩放、触控板没有实机确认。
- v14 及更早的真实数据库、网络盘、磁盘写满、安装中途断电没有实测。
- 正式 release 包没有构建。

**隔离情况**：测试使用独立的 HOME、临时目录和源码副本，没有修改项目代码。安装模块的部分探针用了产品默认的程序发现逻辑，只读枚举了本机真实的卸载注册表和已装程序路径，没有写入，也没有启动任何程序。复现测试与日志留在 `%TEMP%\yezi-review` 的各源码副本和 `notes` 目录里。
