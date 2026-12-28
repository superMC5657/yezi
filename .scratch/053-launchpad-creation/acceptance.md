# 053 · 作品发现与讨论体验验收

[返回规格](spec.md) · [第一阶段验收工单](issues/05-discovery.md)

**结论**　2026-12-29，在 Windows 本地通过第一阶段验收。基线为 `spec/058`（`e873de75`），验证对象为本提交中的客户端和共享核心。广场用现有清单发现作品，用 GitHub Discussions 承载自由分享与追问。此次验收不涉及线上发布。

## 自动化检查

| 检查范围 | 通过 | 跳过 | 说明 |
| --- | ---: | ---: | --- |
| Rust 共享层及架构 | 1,192 | 1 | 目录 591、核心 348、数据库 165、模型 60、架构守卫 26、两组坐标测试各 1 |
| GPUI | 664 | 8 | 主测试 660、滚动测试 4 |
| Tauri | 2,428 | 1 | TypeScript 检查通过，Vitest 193 个文件全部通过 |
| 合计 | 4,284 | 10 | 0 项失败。数字为所运行套件总数，包含广场之外的回归测试。 |

正式前端和 Demo 均通过 Vite 内存构建，未写入网站仓库。跳过项包含一个需要 NSIS 的本机测试、八个 GPUI 原生桌面或专项测试，以及一个需要 `YEZI_052_FIXTURE_DIR` 的 Tauri 集成用例。

## 逐单核对

<a id="issue-01"></a>

### 01 · 分享与投稿边界

只读核对 `superMC5657/yezi-launchpad` 本地版本 `67af2b6` 的 [Issue 表单](https://github.com/superMC5657/yezi-launchpad/blob/67af2b61979172eef3c240aca5dc36fa135c57d1/.github/ISSUE_TEMPLATE/submit-launchpad.yml)和[投稿说明](https://github.com/superMC5657/yezi-launchpad/blob/67af2b61979172eef3c240aca5dc36fa135c57d1/README.md)。首次投稿的 `linked_discussion_url` 可留空。作者可关联自己维护的主帖，也可以在机器人创建的上架帖中回复。客户端没有单独的创作分享表单、Vibe Coding 声明或筛选项。数据仓无需改动。

<a id="issue-02"></a>

### 02 · 项目与讨论身份

- [项目坐标样例](../../tests/fixtures/launchpad-projects.json)和[清单样例](../../tests/fixtures/launchpad-projects-feed.json)覆盖 GitLab 多级子组、自建主机及无效路径。[预检测试](../../crates/yezi-catalog/src/launchpad/preflight.rs)用本地 HTTP 服务核对直连、镜像和离线读取后的项目与讨论身份。
- [讨论坐标样例](../../tests/fixtures/launchpad-discussions.json)覆盖仓库与链接不符、编号越界、无绑定和纯外链。[共享模型测试](../../crates/yezi-model/tests/launchpad_discussions.rs)及两端测试核对同一组样例。绑定无效时不能用旧节点投票。

<a id="issue-03"></a>

### 03 · 缓存与迟到结果

[广场核心测试](../../crates/yezi-catalog/src/launchpad/domain_tests.rs)用临时数据库和本地响应控制请求顺序。

| 验证场景 | 观察结果 |
| --- | --- |
| 强刷完成后旧请求才返回 200、304 或 500 | 界面、预检和重开数据库后的离线读取均使用已接受的新资料。旧请求不能替新快照续期。 |
| 快照满 14 天，或在等待 304 时过期 | 预检和刷新失败后的回退均不再采用过期快照。 |
| 清单提供旧讨论节点，或核验后切换会话 | 写入前核对实际目标。上一会话的核验结果不能复用。 |
| 拉取互动统计期间改绑 | 旧帖结果不写入新帖，同批未改绑作品仍正常更新。 |

<a id="issue-04"></a>

### 04 · 投稿与互动

- [Tauri 投稿测试](../../apps/tauri/src/views/LaunchpadView/LaunchpadSubmitModal.test.tsx)和 [GPUI 投稿测试](../../apps/gpui/src/modals/launchpad_submit.rs)覆盖预检、编辑、迟到回包和打开投稿入口失败。共享预检在仓库探测后读取当前清单，已上架项目提示再次投稿会更新资料。
- [Tauri 广场测试](../../apps/tauri/src/views/LaunchpadView.test.tsx)和 [GPUI 卡片测试](../../apps/gpui/src/views/launchpad/launchpad_card.rs)核对无绑定时顶帖和评论按钮仍可见。无外链时点击不打开弹窗或发送投票，点击卡片主体进入详情。Tauri 还核对了仅有外链时两个按钮均转交该链接。
- [GPUI 讨论测试](../../apps/gpui/src/modals/launchpad_discussion/tests.rs)与 Tauri 广场测试覆盖改绑时的旧详情和迟到回执。离线浏览器演示用同一项目、同编号、不同仓库的两个模拟帖验证了草稿确认。点击「使用此草稿」后可继续编辑原文，没有自动发表。

<a id="issue-05"></a>

### 05 · 作品发现与导航

- [共享筛选样例](../../tests/fixtures/launchpad-filter.json)覆盖默认、空白、分类、大小写与多词匹配。两端测试核对置顶和最新上架使用相同条件，平台统计先于设备勾选，清空设备选择时可先恢复设备。
- [Tauri 深链测试](../../apps/tauri/src/app/hooks/useDeepLink.test.tsx)与 [GPUI 广场测试](../../apps/gpui/src/views/launchpad/mod.rs)核对卡片、深链、清单失败和连续定位。已绑定的项目进入讨论，缺失目标或没有绑定时进入应用详情。离页后不重放旧定位。
- Tauri 离线演示使用虚构项目和模拟登录。NoteFlow 无绑定时保留两个按钮，点击卡片仍可打开详情。浏览器演示只验证前端交互，GPUI 由其自身测试验证。

## 复跑方式

在仓库根目录执行以下 PowerShell 命令。需要本机已缓存的 Rust 依赖及已安装的前端依赖。

```powershell
cargo test --locked --offline -p yezi-model -p yezi-db -p yezi-catalog -p yezi-core --lib --test launchpad_projects --test launchpad_discussions --test architecture_guards
cargo test --locked --offline -p yezi-gpui
Push-Location apps/tauri
try {
    pnpm check
    node --input-type=module -e "import {build} from 'vite'; for (const configFile of ['vite.config.ts','vite.demo.config.ts']) await build({configFile,build:{write:false,emptyOutDir:false}})"
} finally {
    Pop-Location
}
```

## 未执行项

未运行数据仓构建、测试或线上工作流，未创建公开 Issue、PR、讨论或评论，未实测真实账号授权、跨平台安装包或线上发布。实时交流不属于 053 的验收范围。
