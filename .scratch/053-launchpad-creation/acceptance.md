# 053 · 作品发现与讨论体验验收

[返回规格](spec.md) · [第一阶段验收工单](issues/05-discovery.md)

**验收范围**　2026-12-29，Windows 本地，基线 `bdff35c422fe5ad83dc9c4831c21945f3e7e0081`。验证精简版 053 的两批工作区改动及审查修复。广场沿用现有清单、普通投稿和 GitHub Discussions 自由分享。仅使用本地数据、替身和回环服务。

**结论**　下列自动化套件通过。统计使用最终完整运行的结果，不叠加定向测试或重跑次数。较高并发下两项 GPUI 状态等待和一项前端跨视图测试曾超时。GPUI 和前端分别限制为 4 个测试线程和最多 4 个 worker 后，完整套件通过，未放宽断言或超时时间。

## 自动化检查

| 检查范围 | 通过 | 跳过 | 说明 |
| --- | ---: | ---: | --- |
| Rust 共享层及架构 | 1,202 | 1 | 目录 598、核心 351、数据库 165、模型 60、架构守卫 26、两组坐标测试各 1 |
| GPUI | 677 | 8 | 主测试 673、滚动测试 4 |
| Tauri | 2,479 | 1 | TypeScript 检查通过，Vitest 193 个文件全部通过 |
| 合计 | 4,358 | 10 | 0 项失败。数字为所运行套件总数，包含广场之外的回归测试。 |

双壳 `cargo check`、`cargo fmt --all -- --check`、`git diff --check` 通过。正式前端和 Demo 均通过 Vite 内存构建，未写入网站仓库。跳过项包含一个需要 NSIS 的本机测试、八个 GPUI 原生桌面或专项测试，以及一个需要 `YEZI_052_FIXTURE_DIR` 的 Tauri 集成用例。

额外检查使用 Rust 1.101.0。严格 Clippy 在基线已有的 [Linux 显示器工作区计算](../../apps/gpui/src/window/linux.rs#L53) 报 `clippy::chunks_exact_to_as_chunks`。仅在复跑命令中允许该条 lint 后通过，未调整代码或仓库 lint 配置。

## 逐单核对

<a id="issue-01"></a>

### 01 · 分享与投稿边界

只读核对 `superMC5657/yezi-launchpad` 本地版本 `67af2b6` 的 [Issue 表单](https://github.com/superMC5657/yezi-launchpad/blob/67af2b61979172eef3c240aca5dc36fa135c57d1/.github/ISSUE_TEMPLATE/submit-launchpad.yml)和[投稿说明](https://github.com/superMC5657/yezi-launchpad/blob/67af2b61979172eef3c240aca5dc36fa135c57d1/README.md)。首次投稿的 `linked_discussion_url` 可留空。作者可关联自己维护的主帖，也可以在机器人创建的上架帖中回复。客户端没有单独的创作分享表单、Vibe Coding 声明或筛选项。数据仓无需改动。

<a id="issue-02"></a>

### 02 · 项目与讨论身份

- [项目坐标样例](../../tests/fixtures/launchpad-projects.json)和[清单样例](../../tests/fixtures/launchpad-projects-feed.json)共核对 21 组输入，保留最初的 13 组。18 个有效项目进入清单，3 个非法路径只在解析样例中。覆盖 GitLab 多级子组、单标签内网主机、`gitlab-ce.example.org` 及无效路径。[项目往返测试](../../crates/yezi-model/tests/launchpad_projects.rs)核对 URL、规范标识、API 端点和广场深链。[清单测试](../../crates/yezi-catalog/src/launchpad/tests.rs)核对声明主机、讨论编号与置顶引用。[预检测试](../../crates/yezi-catalog/src/launchpad/preflight.rs)用本地 HTTP 服务核对直连、镜像和离线读取后的项目与讨论身份。
- `gitlab:intranet/team/tool` 指向内网主机，同名公开子组使用 `gitlab:gitlab.com/intranet/team/tool`。公开子组 `mygitlab/team` 和 `gitlab_tools/team` 沿用旧短键。其他单标签主机用尾点消歧。例子为 `gitlab:office./team/sub/tool`，卡片及 Issue URL 为 `https://office./team/sub/tool`，解析后的主机和 API 主机为 `office`。未指定平台的 `https://office/…` 仍按默认自建源处理。此处仅验证客户端往返，未验证内网 DNS、浏览器或数据仓接收能力。
- [讨论坐标样例](../../tests/fixtures/launchpad-discussions.json)覆盖仓库与链接不符、编号越界、无绑定和纯外链。[共享模型测试](../../crates/yezi-model/tests/launchpad_discussions.rs)及两端测试核对同一组样例。绑定无效时不能用旧节点投票。

<a id="issue-03"></a>

### 03 · 缓存与迟到结果

[设备授权测试](../../crates/yezi-core/src/services/oauth.rs)在设备码登记、轮询、用户资料请求和登录收尾阶段注入退出或替换登录。过期设备码不能继续授权，当前用户资料及本人顶帖状态保留。回环 GraphQL 服务检查换号和重授权后查询、顶帖请求的授权头。[Tauri 定时器测试](../../apps/tauri/src/components/OAuthAccountCard.poll-leak.test.tsx)覆盖首轮之前、pending 之后及请求在途退出，迟到成功和失败均不能恢复旧轮询。[GPUI 账号测试](../../apps/gpui/src/views/settings/oauth_account_card.rs)核对取消和新授权后的回执代际。

[广场核心测试](../../crates/yezi-catalog/src/launchpad/domain_tests.rs)用临时数据库和本地响应控制请求顺序。

| 验证场景 | 观察结果 |
| --- | --- |
| 强刷完成后旧请求才返回 200、304 或 500 | 清单分流、预检使用的快照查询和重开数据库后的离线读取均使用已接受的新资料。旧请求不能替新快照续期。 |
| 快照满 14 天，或在等待 304 时过期 | 预检和刷新失败后的回退均不再采用过期快照。 |
| 清单提供旧讨论节点，或核验后切换会话 | 写入前核对实际目标。上一会话的核验结果不能复用。 |
| 原生顶帖或取消顶帖返回权限或能力错误 | 回环服务在返回错误前切换令牌、重置会话或替换节点。失效请求只发出查询和原生变更，未写入本地缓存。会话和节点未变时允许回退到表情。 |
| 表情回退发出后详情换节点 | 分别挂起添加和移除表情的请求，新详情先写入同仓同号的新节点。旧成功回执被拒绝，节点、票数与本人态保持新值。 |
| 拉取互动统计期间改绑 | 旧帖结果不写入新帖，同批未改绑作品仍正常更新。 |

<a id="issue-04"></a>

### 04 · 投稿与互动

- [核心预填](../../crates/yezi-catalog/src/launchpad/submission.rs)、[Tauri IPC](../../apps/tauri/src/services/api/ipcArgsNaming.test.ts)、GPUI 和 [Demo 测试](../../apps/tauri/src/utils/launchpadSubmit.test.ts)核对托管源、规范键、主机、完整仓库路径与预检截止时间。预检回执沿用 14 天窗口，达到截止秒即失效。不同托管源、空字段、错误拆分、过期或未通过的目标不能用于构建。大小写、短前缀及 `.git` 等价写法可用，18 个有效项目从最终 `repo_url` 回读仍指向原项目。
- GPUI 在 `submit_to_github` 的浏览器调用处替换为延迟任务。真实菜单重选当前分类或档位、重复点击及改回原稿不会重复打开同一 URL。测试覆盖文本编辑、菜单更改、弹窗叠放与移除、关闭重开、切页返回，以及当前失败后重试。
- [Tauri 投稿测试](../../apps/tauri/src/views/LaunchpadView/LaunchpadSubmitModal.test.tsx)和 [GPUI 投稿测试](../../apps/gpui/src/modals/launchpad_submit.rs)覆盖预检、编辑、迟到回包和打开投稿入口失败。共享预检在仓库探测后读取当前清单，已上架项目提示再次投稿会更新资料。
- [Tauri 广场测试](../../apps/tauri/src/views/LaunchpadView.test.tsx)和 [GPUI 卡片测试](../../apps/gpui/src/views/launchpad/launchpad_card.rs)核对无绑定时顶帖和评论按钮仍可见。无外链时点击不打开弹窗或发送投票，点击卡片主体进入详情。两端均点击了纯外链卡片的两个按钮，核对转交给替身的链接。GPUI 交互断言见[视图测试](../../apps/gpui/src/views/launchpad/mod.rs)。
- [GPUI 讨论测试](../../apps/gpui/src/modals/launchpad_discussion/tests.rs)与 Tauri 广场测试覆盖改绑时的旧详情和迟到回执。同一项目分别换编号、换仓库和连续改绑，确认前一级和二级回复均不可用，确认后恢复原文且不自动发表。两端均点击了回复按钮，核对二级回复指向新帖的一级评论。GPUI 核对空正文及有正文时改绑、切换账号时清空未插入的图片地址、说明和错误，同帖关开工具保留输入。解绑后两端均隐藏 QQ 和 Discord 邀请，绑定有效但讨论加载失败时保留合法邀请。

<a id="issue-05"></a>

### 05 · 作品发现与导航

#### 广场主页专项验收

以下结果单独记录，不累加到上方第一阶段统计。

- [Tauri 视图测试](../../apps/tauri/src/views/LaunchpadView.test.tsx)与 [GPUI 视图测试](../../apps/gpui/src/views/launchpad/mod.rs)核对同一网格中的置顶顺序、筛选后总数、刷新期间保留卡片并隐藏角标、空清单与失败状态。普通作品分别在上架时间和讨论热度上领先，切换排序后仍排在置顶作品之后。GPUI 另测跨行重排、分组边界和末行空位，Tauri 另测搜索地标与清除操作。
- Windows 本地执行 `cargo test --locked -p yezi-gpui launchpad`，58 项通过。Tauri 类型检查通过，Vitest 全量 193 个文件中 2,481 项通过、1 项跳过。
- [Chromium 布局检查](../../scripts/test-narrow-tauri-launchpad.py)在本地 Demo 的 1120 × 720 窗口运行。中文和英文各测 4 组，覆盖 100% 和 150% 缩放、220 和 280 的侧栏宽度、14 和 16 号字体。8 组均通过，标题、角标、搜索框、刷新和投稿按钮无重叠。该检查使用浏览器，未启动原生 WebView。

安装 Python Playwright 后，在仓库根目录运行 `python scripts/test-narrow-tauri-launchpad.py`。使用本机 Chrome 时可附加 `--chromium "C:\Program Files\Google\Chrome\Application\chrome.exe"`。

#### 筛选与导航

- [共享筛选样例](../../tests/fixtures/launchpad-filter.json)覆盖默认、空白、分类、大小写与多词匹配。两端测试核对置顶和最新上架使用相同条件，平台统计先于设备勾选，清空设备选择时可先恢复设备。
- [Tauri 深链测试](../../apps/tauri/src/app/hooks/useDeepLink.test.tsx)与 [GPUI 广场测试](../../apps/gpui/src/views/launchpad/mod.rs)核对卡片、深链、清单失败和连续定位。已绑定的项目进入讨论，缺失目标或没有绑定时进入应用详情。离页后不重放旧定位。
- GPUI 在等待清单时分别打开详情、开发者、合集、深链安装确认及后台安装队列的校验确认。清单成功和失败均不会将旧项目压到新弹窗上。未知视图保留待消费定位。检查普通切页、返回和连续定位只消费当前目标，弹窗修订由 [NavigationStore](../../apps/gpui/src/stores/navigation.rs) 统一维护。

### Demo 离线复验

- 投稿预检区分未收录、仅目录、仅广场和两者均收录。使用内置 `localsend/localsend`、`acme/hyper-term`，并在内存中将后者加入本地收录，核对重复标志、级别和更新资料提示。
- [Demo 处理器测试](../../apps/tauri/src/demo/handlers/demoStore.test.ts)每例重置内存状态，读取[内置清单](../../apps/tauri/src/demo/handlers/launchpad.ts)。NoteFlow 无绑定且不参与讨论同步。HyperTerm 使用默认讨论仓库的 101 号帖，ClipNest 使用 `quietbyte/clipnest` 的 101 号帖。向前者写入评论、回复、投票和表情后，后者保持原状，混用节点会被拒绝。仓库名称大小写不影响匹配。
- [广场视图测试](../../apps/tauri/src/views/LaunchpadView.test.tsx)在 JSDOM 中把 NoteFlow 注入模拟清单，分别传入空链接和 `https://example.com/forum`。两个按钮均保留，只有有效链接调用模拟的 `openUrl`，点击卡片主体进入应用详情。改绑测试依次注入 `a/forum#1`、`a/forum#2`、`b/forum#2`，用延迟回包核对草稿和写入目标。
- 本轮使用自动化测试和内存构建，未在真实浏览器手动操作或访问 GitHub。

## 复跑方式

在独立 PowerShell 窗口的仓库根目录执行以下命令。代理和离线变量只供该窗口使用。需要本机已缓存的 Rust 依赖及已安装的前端依赖。

单独复跑前端关键场景可用 `pnpm --dir apps/tauri exec vitest run src/demo/handlers/demoStore.test.ts src/views/LaunchpadView.test.tsx src/utils/launchpadSubmit.test.ts src/services/normalizeId.test.ts src/views/LaunchpadView/LaunchpadSubmitModal.test.tsx src/services/api/ipcArgsNaming.test.ts src/components/OAuthAccountCard.poll-leak.test.tsx`。

```powershell
$env:CARGO_NET_OFFLINE = 'true'
$env:COREPACK_ENABLE_NETWORK = '0'
$env:npm_config_offline = 'true'
$env:HTTP_PROXY = $env:HTTPS_PROXY = $env:ALL_PROXY = 'http://127.0.0.1:1'
$env:NO_PROXY = 'localhost,127.0.0.1,::1'
cargo test --locked --offline -p yezi-model -p yezi-db -p yezi-catalog -p yezi-core --lib --test launchpad_projects --test launchpad_discussions --test architecture_guards
cargo test --locked --offline -p yezi-gpui -- --test-threads=4
cargo check --locked --offline -p yezi-gpui -p yezi-tauri
cargo fmt --all -- --check
git diff --check
cargo clippy --locked --offline -p yezi-model -p yezi-catalog -p yezi-core -p yezi-gpui -p yezi-tauri --all-targets -- -D warnings -A clippy::chunks_exact_to_as_chunks
Push-Location apps/tauri
try {
    pnpm check --maxWorkers=4 --minWorkers=1
    node --input-type=module -e "import {build} from 'vite'; for (const configFile of ['vite.config.ts','vite.demo.config.ts']) await build({configFile,build:{write:false,emptyOutDir:false}})"
} finally {
    Pop-Location
}
```

## 未执行项

未运行数据仓构建、测试或线上工作流，未创建公开 Issue、PR、讨论或评论，未实测真实账号授权、跨平台安装包或线上发布。实时交流不属于 053 的验收范围。
