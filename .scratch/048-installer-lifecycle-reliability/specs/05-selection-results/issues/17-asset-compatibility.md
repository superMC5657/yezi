# Issue 17 · 统一三平台构建资产的兼容性与自动选择

Status: resolved
Blocked by: 03, 05

[S05 · 跨平台选包、仅下载与安装结果](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · 共享选包。直接前置为 [03](../../01-deb-install/issues/03-deb-variant.md)、[05](../../01-deb-install/issues/05-install-capability.md)。直接后续为 [18](18-download-only-formats.md)、[22](../../06-linux-formats/issues/22-linux-portable.md)、[23](../../06-linux-formats/issues/23-rpm-lifecycle.md)、[25](../../07-windows/issues/25-windows-portable.md)、[26](../../07-windows/issues/26-windows-system-install.md)、[31](../../08-macos/issues/31-mac-portable.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 用户目标

同一 Release 同时提供不同产品、架构、运行环境和安装形式。用户从首页、详情或批量更新发起操作时，应取得与设备和原安装兼容的同一构建。允许用户单独下载其他构建。

## 生产入口

- `crates/yezi-assets/src/{single,context,rank,checksum,lib}.rs`
- `crates/yezi-catalog/src/{github/detail_fetch/mod,github/detail_assets,repositories/detail_service}.rs`
- `crates/yezi-desktop/src/installer/{download,plan,engine}.rs`

## 共享核心的实施范围

1. 从原始 Release 走 analyze_release 和缓存重分类 heal_release_assets_with_gate。让 yezi-assets 在相同宿主事实和操作上下文下给出可比较的候选。系统能力由桌面层提供，复用 03 的 deb 变体和 05 的动作判断。区分产品、频道、OS、CPU、ABI、安装布局及是否有对应校验项。
2. 先排除明确不兼容项，再按原有产品和布局、可用的本机构建、通用构建与已证实可运行的兼容构建排序。未知架构不等同于确认支持所有架构。保留唯一合理候选进入文件核验的机会，不能仅按名字典序、大小或下载量跨产品切换。
3. 区分新装、已有实例更新、用户显式选包与仅下载。重试保留原选择意图，显式文件消失时不换包。多个不等价候选无法区分时，单项提供选包，批量记录待选择并继续。计划执行前用真实文件和布局再核实。
4. 两壳使用 Core 返回的首选项、候选操作和原因。展示排序不改变默认选择。缓存可以保存资产事实，不得把另一设备或旧安装实例的推荐当作当前安装决定。

## 实施验收清单

- [x] 本地 HTTP 提供同仓库多产品、stable 与 canary、主程序与辅助工具。打乱顺序，分别走首次请求、304、旧缓存重分类、强制刷新。记录实际请求文件、官方摘要与最终规划，三者一致。
- [x] 覆盖 Windows x86、x64、ARM64 及可用兼容模式，macOS Intel、Apple Silicon、Universal，Linux x86_64、aarch64、glibc、musl、静态程序和多发行版包。分别验证原生首选、唯一合法备选、明确不兼容和信息不足。
- [x] 同一应用分别已有 MSI、独立文件、应用包、deb、rpm 和 AppImage 时验证原位更新不跨布局，只有其他产品或不匹配架构时不启动安装器。校验摘要必须属于最终选中的文件。
- [x] 两壳首页、详情、列表、批量及重试在相同模式下选中同一资产。变更系统能力、实例或选择时旧异步结果不能覆盖新选择。重跑 03 的 deb 选包场景，与 02 集成后复测防降级。

## 边界与交付

17 负责可复用的候选判断和默认选择。格式专属内容核验留在 20、22–26、31。03 与 05 不依赖本项。35 可提前执行 deb 专项，最终验收需复测本项。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- 默认候选覆盖 `cargo test -p yezi-assets --lib automatic_choice_is_independent`：倒序输入、同仓库多产品、beta/canary、同得分本地化包、明确不兼容 CPU、Windows x86 兼容构建；无法区分的文件请用户选择。自动更新使用已记录的发布资产名作为产品和频道约束；首次安装不据此将不同产品混为一组。
- 文件名是规划证据，不替代实际文件、安装身份或运行时 ABI 核对。发行版原生操作和 Windows/macOS 兼容运行时由 35–38 单独验收；下列环回请求和双壳测试不能算这些原生结果。

### 原始验收逐项对照

1. 已验：同一环回 Release 的首次、304、SQLite 旧投影自愈和强制刷新均命中同一默认候选；实际 GET、落盘字节、官方摘要及规划一致。
2. 已验共享判断：三平台多 CPU、原生/通用/已明确启用的兼容运行模式及未知条件；没有凭命名推定实际兼容层。不是各系统的原生安装验收。
3. 已验共享规划：以往安装的 MSI、独立文件、应用包、deb、rpm、AppImage 均不跨产品、架构或布局。没有可用后端时不能升级为部署成功；详见下方六布局 HTTP 正反对照。
4. 本节写于联测期间；最终结果见文末。Tauri 与 GPUI 首页/详情和队列使用相同的自动或显式意图；列表、批量、重试及变更选择后的实测完结情况以下方记录为准。

bf6085f9、a6fb609e：Linux 固定 ea8b3fcc 的 `same_default_asset_survives_304_cache_healing_and_refresh_before_download` 已通过：相同 Release 产品、渠道、后置 CLI 与主包，正反顺序，首次 / 304 / SQLite 旧资产重分类 / 强刷，与真实 GET、文件字节、官方摘要及安装规划各自核对。1c43f0e8 固定 b72b476c `cargo test -p yezi-assets --lib` 22/22；x86_64 和 aarch64 同类构建按已知 GNU/musl 优先，静态为可检查的替代，未知宿主不硬猜，名字不是执行凭据。只把动态链接 YeZi 自身实际使用的运行时作宿主证据。静态宿主不得据编译环境虚报目标系统；这次测试不代替 Windows/macOS 真机验证；六布局和两壳的实际联测另列如下。

00cc7549：`release_http_keeps_six_installed_layouts_on_their_own_artifact` 在同一仓库的六种已装布局（MSI、独立 EXE、AppX、deb、RPM、AppImage）分别载入 SQLite 旧实例及真实回环 Release、SHA256SUMS。自动/明确选择都得到同一新文件和实际校验值；显式改错产品、错 CPU 或错安装布局在获取负载前拒绝，唯一包 GET 与实际文件哈希同属于最终候选。此前显式选件绕过布局、MSI 可误转 Setup、AppX 与普通安装程序直到取件后方才区分，本轮已修复。受控 AppX 能力是经注入的已证明可部署条件，不代表此 Linux 机器已原生执行 Windows 安装器。

b8129699：`native_universal_and_confirmed_guest_order_across_desktop_host_facts` 逐组覆盖 Windows x86/x64/ARM64、Mac Intel/Apple Silicon 与 Linux x86_64/aarch64：原生优先、通用构建优先于已确认可运行的兼容架构、仅一个合法候选、未知可核验以及明确不兼容。只有被系统证实启用的 x86/x64 来宾才是 Windows 自动备选；不能凭 x64/ARM64 名称推断。macOS 只有实际正在翻译执行的 Intel 进程才视为具有所见的 Rosetta 能力，不触发安装。Assets 23/23；六种实际 ELF、跨 CPU/多发行版 deb 和先前的 GNU/musl/静态用例另见 03、31。架构交付另验真实链接的 Mach-O 客体、原生/Universal 切片与既有实例的来宾更新；`cargo check --locked --offline --target x86_64-pc-windows-gnu -p yezi-assets` 已实过，不等于 Windows/Rosetta 原生运行或兼容层系统提示验收。

缓存与来源：b8129699 的 HTTP 首次/304/历史自愈保留 GitHub 大整数资产 ID。来源指纹的计算输入包括原资产 ID、源 URL、名称、长度、发布标签和声明摘要，不使用缓存时钟。回执只携带指纹，不回显原始 URL 或授权凭据。GPUI 完整实际详情和 Tauri 组件同测已验证相同内容跨 304 保留“目录”；无摘要须匹配稳定 ID/源地址/长度，证据不足不投影旧文件，任务列表仍可定位原件。


原第 4 项入口对照：
- 首页：GPUI 精选首卡 Hero，Tauri 首页 Hero，都经原有快速安装入口发送 Install、未指定资产。列表：两壳在位行上的“更新”发送 Update、未指定资产。批量：“全部更新”走两壳正常批次，并保留同样的 Update 自动意图。共用 `tests/fixtures/selection_entry_release.json` 将这些入口的模式/文件选择与真实环回候选计划、唯一资产 GET、已核实 SHA 和落盘字节连起来。Tauri 真实 React → 安装和更新 Hook → 生产 JS IPC 编码；GPUI 实际绘制按钮 → 队列请求。桥接测试的终点为 IPC/请求，Core 环回在对应模式重放；不是两壳原生桌面窗口到安装器的一次进程贯通。
- 详情与重试：已通过的 GPUI 默认按钮及真实资产抽屉区分实时自动意图和确切文件，失败重试分别保持原语义；Tauri AppDetailModal 对过期选择、缺少来源和回执失效有对照。观察到的 Windows 应用包经现有行选择、两壳下载失败重试保持确切同一资产，不继承另外一个版本的确认。
- 旧便携验收仍要求已显示默认文件和布局、路径选择及取消不下发；未经选件的自动提交不应固定显示文件名。Scoop / 更新门禁的旧回归采用真正同布局的旧便携实例，不将 Setup 与 AppImage/DMG 混用为“可进入未校验确认”的夹具。


独审追加复测：完整缓存同时绑定实际 Release 验证标识及 OS、CPU、已确认的兼容运行能力。即使 Release 返回相同 ETag/304，宿主能力改变也会重新核对原来不符合条件的校验清单，而不是把“未尝试”当作“无摘要”；同能力重复读取不重新拉取。只在同一发布和同一资产仍可证时保留旧摘要，不借用其他发行代或文件的摘要。环回复测入口：Catalog 的 same_etag_rechecks_newly_eligible_sidecar_without_repeating_stable_plan 和 Core 的 download_only_verifies_the_exact_sidecar_after_same_release_guest_enablement，不声称在 Windows 或 macOS 真机启用了兼容层。

**最终验收（实施，不含原生发布）。** 在代码 `31c1b120`，两条独立 SQLite 连接配合延后返回的真实 HTTP 304/200，同一 Release 的新摘要不会被迟到的旧结果改写。宿主允许新架构后，Core 从实际 sidecar 取回摘要，选中的文件、真实 GET、哈希与落盘字节完全一致；同一能力重复读取不重复取摘要。GPUI 四项实跑；Core 另跑原 03 的旧外架构 deb 与改名资产、02 的强制复验防降级、跨首次/304/强刷的同一实际文件，共三项通过。与上文同一请求数据的 Tauri 点击及重试测试合看，签收第 4 项；IPC 录制与 Core 实际传输是分段验证，不是目标系统端到端部署。
