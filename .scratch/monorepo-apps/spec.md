# YeZi 双客户端 Monorepo 迁移计划

状态为提案。目标是让两个客户端能分别开发、测试和发布，同时让共享逻辑的改动在同一提交上接受双端验证。本文只规划迁移。

## 目标结构和约束

| 当前位置 | 目标位置 | 归属 |
| --- | --- | --- |
| 根 src/、index.html、tsconfig.json、vite.config.ts、vite.demo.config.ts、vitest.config.ts | apps/tauri/ 下同名文件或目录 | React、TypeScript、Web Demo 和测试 |
| 根 package.json 的应用依赖与开发脚本 | apps/tauri/package.json | 含 Tauri CLI |
| src-tauri/ | apps/tauri/src-tauri/ | yezi-tauri 薄壳 |
| crates/yezi-gpui/ | apps/gpui/ | yezi-gpui 薄壳及其私有资源 |
| src-tauri/icons/ | assets/brand/icons/ | 两端共享的已生成品牌资源 |
| 根目录两个 app-icon*.svg | 原位保留 | 两端共用的源图，保持外部引用有效 |
| crates/ 下其余包、config.toml、catalog.json、tests/fixtures/ | 原位保留 | 共享实现、配置和测试数据 |
| Cargo.toml、Cargo.lock、.cargo/、xtask/、scripts/、packaging/、.github/ | 原位保留 | 工作区、工具和发布基础设施 |
| package.json、pnpm-workspace.yaml、pnpm-lock.yaml | 根目录 | 私有命令入口、包管理器版本、工作区和唯一 JS 锁文件 |

沿用 [ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md)。两个壳只经 yezi-core 访问业务能力，禁止跨应用读取源码或资源。共享包不添加按壳切换的实现。根工作区仍需两份应用清单可见，独立开发按「完整检出后仅安装和构建目标端」验收。

保留包名、二进制名、默认通道、应用标识、数据目录、更新清单和版本同步规则。根 package.json 继续参与版本同步，应用 package.json 设为 private 且不另设产品版本。Tauri 用 v*，GPUI 用 gpui-v*，可分别选提交发布。若要求两份发行包共享完全相同的源码基线，两个标签指向同一提交。独立版本号、长期产品分支、业务功能补齐均不在本次范围。

## 开发入口

以下是迁移后的目标命令，均从仓库根执行。根 pnpm 脚本向 apps/tauri 转发参数，应用自身的脚本直接调用工具，避免递归。

| 场景 | 命令 | 环境要求 |
| --- | --- | --- |
| 共享 Rust 开发 | `cargo test --locked --workspace --exclude yezi-tauri --exclude yezi-gpui` | Rust、共享包及 xtask 的系统依赖 |
| GPUI | `cargo run --locked -p yezi-gpui`、`cargo test --locked -p yezi-gpui` | Rust 和 GPUI 平台库，无需 Node、pnpm、WebKit 或 dist |
| Web 和 Demo | `pnpm install --frozen-lockfile` 后运行 `pnpm dev`、`pnpm check`、`pnpm build`、`pnpm build:demo` | Node 22 和仓库固定的 pnpm，纯 Web 检查无需编译 Rust |
| Tauri 桌面 | `pnpm tauri dev`、`pnpm tauri build` | Web 环境、Rust、Tauri 平台库，无需 GPUI 专用库 |

保留 Cargo 的 default-members，开发文档明确使用 -p。双端并行开发可使用短期 worktree，或给各终端单独设置 CARGO_TARGET_DIR。默认沿用根 target，避免发布脚本找不到安装包。编译缓存按系统、工具链和任务隔离。

## 实施顺序

每一步独立提交并保持可构建。前四步保留全量 CI，最后才启用按路径跳过任务。

### 1. 建立基线，解除品牌资源依赖

- 记录 cargo metadata 的成员、包名、默认成员，保存两端构建产物清单、图标哈希、Demo 入口和现有测试结果。核对尚在开发的 GPUI 分支，先合并高冲突改动或约定迁移后的重放顺序。
- 用 git mv 移动图标。同步调整 GPUI build.rs、xtask 的 icons 和 bundle、scripts/gen-app-icon.mjs、Tauri bundle.icon、前端资源引用及 architecture_guards.rs。保留 GPUI 私有 UI 图标原位。
- 在 Windows 验证资源嵌入和 Tauri 默认图标查找，在 macOS/Linux 验证 icns 和 hicolor。若工具要求壳内默认路径，构建时从共享目录生成所需文件并忽略产物，禁止提交第二套图标。验证两条图标生成入口和无 Node 的 GPUI 构建。

### 2. 移动 GPUI

- 用 git mv 将 crates/yezi-gpui 移至 apps/gpui。一次更新 workspace.members、default-members、构建脚本、架构测试清单、打包工具、AGENTS.md 和开发文档。核对版本工具能按新路径枚举成员。
- 验收时对比 cargo metadata，检查 GPUI 单包编译、测试、启动和无签名打包。验证只装 GPUI 所需依赖的干净环境，同时保持 Tauri 现有构建通过。

### 3. 整体移动 Tauri 和 Web

- 同一提交搬迁 React 和 Rust 壳，保持 src-tauri 与 dist 的相对关系。更新 Cargo 两处成员列表、Rust 路径、架构测试、薄壳白名单、.gitignore 及 AGENTS.md。移动与格式化分开，保留文件历史可读性。
- 在 pnpm-workspace.yaml 仅登记 apps/tauri，保留 allowBuilds。拆分根与应用脚本，更新锁文件 importer，检查依赖版本无意外漂移。根目录保留 bump、release、icons，确保脚本能定位应用内 CLI。同步修改 Node 和 xtask 两套版本工具及测试，比较 dry-run 写入目标。
- 统一 Vite、Vitest、TypeScript 对根 config.toml、catalog.json、yezi-model 数据和 tests/fixtures 的解析。检查开发服务器访问范围、HTML 资源、IPC 命令对齐、窗口尺寸、禁止直接调用和计数显示等测试的扫描根，断言扫描结果非空。
- Tauri 命令从 apps/tauri 执行，验证 beforeDevCommand、beforeBuildCommand 和 ../dist。同步更新 ci.yml 的上传与下载路径、release-tauri.yml 的版本读取和各平台构建工作目录，保留根 target 产物收集。
- Demo 的 src/demo/handlers/plugins.ts 显式读取根 package.json，测试返回的版本为根版本加 `-demo`，防止相对导入误读应用清单。Demo 本地默认路径从仓库根推导至 yezi-webx/public/live-demo。CI 显式指定仓库内绝对输出目录并让 deploy-demo.yml 从同处读取。因 emptyOutDir 会清空目标，验收只写独立临时目录，检查 base、静态资源和模拟数据，禁止覆盖网站或实际部署。
- 验收包括冻结安装、Web 检查、双端启动、三平台构建及无发布的打包检查。更新 README、中文 README、CONTRIBUTING、CONTEXT 和相关操作文档，补充 ADR 记录目录与资源归属。核对旧路径残留，历史提案可保留原文。

### 4. 拆开 CI 依赖图

保留 CI 工作流的 PR、main push 和手动入口。先全跑新任务，对照原有检查，确认一致后移除原 rust 任务。

- Web 在 Linux 做冻结安装、类型检查、Vitest 和 Vite 构建，上传 apps/tauri/dist。Demo 构建验证独立执行，部署仍沿用原授权事件。
- Tauri Rust 是唯一需要下载 Web 产物的任务。GPUI 和共享 Rust 可立即并行。三个 Rust 任务分别使用 -p yezi-tauri、-p yezi-gpui、--workspace --exclude yezi-tauri --exclude yezi-gpui，均覆盖 Windows、Linux、macOS，分别执行 Clippy 全目标拒绝警告和测试。按任务拆分 Linux 系统依赖。
- Linux 单独跑格式和 yezi-core 的 architecture_guards 集成测试，任一壳变更也检查清单、薄壳白名单及共享资源。保留 main 和手动运行的全工作区联合检查，覆盖联合构建时的 Cargo 特性组合。
- 新增固定名称的汇总检查，核对实际结果与预期任务集合。必跑任务失败、取消或意外跳过均阻止通过。切换前核对分支保护中要求的旧检查名，先验证新检查再移除旧要求。

### 5. 启用 PR 路径分流

| 变更 | Web | Demo 构建 | Tauri Rust | GPUI | 共享 Rust |
| --- | --- | --- | --- | --- | --- |
| apps/tauri/src-tauri/** | 是 | 否 | 是 | 否 | 否 |
| apps/tauri/ 其余文件、pnpm 锁和配置 | 是 | 是 | 是 | 否 | 否 |
| apps/gpui/** | 否 | 否 | 否 | 是 | 否 |
| crates/**、Cargo 清单与锁、共享配置/资源/夹具、工具、工作流 | 是 | 是 | 是 | 是 | 是 |
| 仅文档或 .scratch/** | 否 | 否 | 否 | 否 | 否 |

分类和汇总始终运行。文档白名单仅覆盖确定无构建用途的路径。代码变更附加格式与架构检查。按 PR 合并基点计算差异，重命名同时考虑新旧路径，多项变更取并集。未知路径、无法获取基点或差异不完整时全跑。分类器本身失败时汇总失败。用单端、双端、删除、跨目录重命名、共享锁更新、纯文档和未知路径样例回归，并模拟 Web 失败确认 GPUI 仍可完成。

发布工作流保持标签触发，不套用 PR 路径过滤。分别核对版本解析、安装包路径、签名输入和稳定版/预览版更新清单。迁移验收不推标签、不上传发行包、不发布更新。

## 回退与完成条件

路径分流漏检时先恢复全跑。任务拆分出错时恢复适配新目录的全量工作流。目录或资源变动导致构建失败时按提交逆序回退，清单、测试、脚本与目录一起恢复。避免长期双路径兼容。

完成需提供两端干净环境的构建记录、三平台检查结果、CI 分流样例、Demo 预览和两套打包清单对照。共享能力变更仍需同一提交验证两端的参数、事件和行为，目录迁移不替代功能一致性测试。
