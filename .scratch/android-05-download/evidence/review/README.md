# Android 05 · 两轮审查和复验

2027-01-01，`dev-android`。固定基线 `52080d1a1e2ff0f60964f26fc5740155b803fe36`，交付 `0e78be26fc93f86ce18457629c760b990ff6eebd`，第一轮修复 `f8a5e2cb65264c0f33c019bbc9577b11839fe48a`，最终被测源码 `56716e485aac94d7ff78664c4538c55a4295dbf2`。只验收 05。见[原始验收](../README.md)和[本次设备记录](emulator/README.md)。

两轮分别执行 `git rev-parse <基线>`、`git diff --merge-base <基线>`、`git ls-files --others --exclude-standard` 和 `git log <基线>..HEAD --oneline`。第一轮 96 个文件，提交 6c59317b、0e78be26。第二轮 97 个文件，增加 f8a5e2cb。两次未跟踪均为空。每轮由两名全新上下文代理并行独立核查规范与规格。第二次修复后仅验证。

## Standards

| 轮次 | 依据 | 发现与处理 |
| --- | --- | --- |
| 1 | ADR-0004 §1、AGENTS.md | 同次尝试的取消可遮住已取得的摘要不符。注册表允许同标识的完整性告警覆盖取消，拒绝影响新标识 |
| 1 | ADR-0041 恢复顺序 | 旧快照失败会禁止新终态的重试。读失败与成功回执一同受修订号约束 |
| 1 | logging.md §3、§7 | 缺下载起止诊断。按尝试生成追踪标识，记录结束原因，进度循环不写日志，不写 URL、路径或签名 |
| 1 | Duplicated Code，判断建议两项 | 合并重复的空间不足与选择失效反馈，删除重复分支。恢复和再次核验共用目录、文件类型、长度与摘要检查 |
| 2 | android-shell.md 命令参数 | 取消命令会忽略同级多余参数。启动和取消共用外层校验，内层继续拒绝未知字段 |
| 2 | count-display.md 零值与间距 | 入口隐藏零值，标题保留已确认的零，失败时两处隐藏数字，保留可读旧行。使用共享角标间距 |
| 2 | Duplicated Code，判断建议一项 | 目录、选包、传输和证书指纹共用模型层的严格 SHA-256 十六进制格式判断，各自保留业务结论 |

## Spec

| 轮次 | 要求 | 发现与处理 |
| --- | --- | --- |
| 1 | 05-03 包破损与 ABI | 只取原生库目录名会误判错放的库。Kotlin 读取 ELF 头的类型、位数和机器类型，补错放和截断签名样本。不加载或执行库 |
| 1 | 05 摘要不符 | 同次尝试优先保留已取得的不符和实测摘要。旧尝试不能覆盖重试 |
| 1 | 05-02 迟到启动 | 超时或 WebView 重建后的旧启动可能替换较新的任务。请求携带用户看到的上一次尝试标识 `previousAttemptId`，首次为空。核心持锁比对，拒绝旧前序 |
| 1 | 05-04 不可取得、冲突 | 重试同一份不可用校验依据没有效果。任务页改为进入详情刷新并重新选择，实际摘要不匹配仍可重新下载 |
| 1 | 总规格的能力不可用 | 没有设备事实时保留候选浏览并提示重新读取，隐藏不可执行的下载动作 |
| 2 | 05-04 重试 | 下载结束或重试时凭据过期。任务页提供查看详情，刷新后即使是同一个选择键，也能再试并由核心重新核实 |
| 2 | 05-04 切页恢复 | 任务列表与详情共用滚动容器导致丢位置。保留任务列表，详情独立滚动，返回时还原触发按钮焦点 |

未发现超出 05 的业务功能。两轴分别统计，Standards 8 项（5 项规范、3 项判断），最高风险为取消遮住摘要不符。Spec 7 项，最高风险为已测得的不符告警丢失。

## 失败复现与工具链

Windows 10.0.19045 x64 MSVC，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，TypeScript 5.9.3，Vitest 3.2.7，Vite 6.4.3，Python 3.13.0，OpenSSL 3.5.5。宿主用仓库外新 APPDATA、LOCALAPPDATA、TEMP、TMP，移除 Android/JDK 环境，保留工具缓存。只用临时库、自有样本、固定响应和回环服务。

- 交付版原有移动 68 项通过，构建提示重复的 `no_space`。新增回归在修复前执行 `cargo test --locked --offline -p yezi-core --lib apk_download::`，两项失败，分别读到 Pending 和接受了迟到请求。移动 `pnpm --dir apps/mobile exec vitest run tests/downloads.test.tsx` 4 项失败，覆盖迟到读失败、设备信息缺失、摘要不可取得和冲突。
- 第二轮修前同一移动命令 3 项失败，覆盖零值角标、结束过期、重试过期。调试期间分别纠正了标题文本所在元素和已隐藏任务列表也含进度文字的测试定位，最终按可见页面和角色断言。新增测试仍检查原来的 6 个 HTTPS 场景，另在核验时取消一次，立即重试，验证迟到读取结果已无法交付。

## 浏览器与前序入口

独立输出目录下执行 `pnpm --dir apps/tauri build:demo`、`pnpm --dir apps/mobile exec vite build --outDir $env:MOBILE_OUT_DIR` 和 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR <输出目录> --downloads`。另分别以 `--apk` 和无参数运行 04、03。Playwright 1.56.0 / Chromium 141.0.7390.37 三组通过。Demo 有分块大小提示。浏览器使用固定 IPC，无法代替 Android 文件和进程测试。

- 目视对照 Tauri 1280×860 [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)和移动 390×844 [开始](browser/mobile-start.png)、[进度](browser/mobile-progress.png)。中性画布、按钮、标题与辅助文字层次相符。手机使用单列和独立触控行，检查可见按钮至少 44 CSS px。
- [我的](browser/03-mine.png)空任务入口无数字，[04 离线同名换包](browser/04-offline-replaced.png)清除旧选择。[取消重建](browser/mobile-cancelled.png)、[暂时不可取得](browser/mobile-unavailable.png)、[长列表返回](browser/mobile-list-return.png)均实测。脚本比较进入详情前后的滚动值和按钮焦点。
- 844×390 [未知长度](browser/mobile-landscape.png)、[不匹配](browser/mobile-mismatch.png)，320×568 [140% 字号](browser/mobile-large.png)下证书可换行，无横向溢出。[未校验](browser/mobile-unverified.png)、[摘要通过但包名错误](browser/mobile-identity.png)和[相符](browser/mobile-verified.png)分别展示，均无安装成功提示。

## 最终提交的宿主结果

Tauri 注册表的 `commands::download_asset` 和 GPUI 的 `stores/app_store/install.rs::download_asset_only` 调用 `InstallerFacade::download_bound`，经 `services/installer_download.rs`、桌面 `DownloadSession` 到 `yezi_net::transfer`。两个取消入口均传尝试标识。移动端用 `CoreRuntime::start_apk_download` 从 04 的最新缓存投影复核选择，单独管理应用私有文件。回归只使用受控输入。

| 验证 | 结果 |
| --- | --- |
| `pnpm --dir apps/mobile check` | 类型检查、4 文件 76 项通过，下载 26 项。含可见详情同键重试、角标、25 行任务列表、返回两级焦点、旧快照失败、迟到启动回执、轮询与手动刷新交错 |
| `pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build --outDir <独立目录>` | 类型检查、198 文件 2,592 项和构建通过。React 有 act 提示。使用 TEMP 同级的独立 YEZI_052_FIXTURE_DIR，写入单元素数组形式的 tests/fixtures/split_release.json。先用工作区 core、Tauri、GPUI 测试二进制依次跑 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、`split_draft_keeps_the_same_release_repo_in_both_issue_paths`、`split_confirm_displayed_release --ignored`，各 1 通过。只处理模拟回执 |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings` | 均通过 |
| 首次 `cargo test --locked --offline --workspace --no-fail-fast` | 2,884 通过、1 失败、59 忽略。浏览器独立构建目录在仓库内，`static_assets_stay_single_source` 报告两份打包后的 app-icon-small SVG。将本次两个独立产物目录移到仓库外后原命令完整重跑，保留资源守卫 |
| 同命令完整重跑 | 2,885 通过、0 失败、59 默认忽略。[宿主回执节选](host.txt)逐名比对开发日志 2,883 项，无缺失。新增迟到启动、同次摘要不符优先且不得覆盖重试两项。包括 29 项架构守卫、397 项核心、15 项移动壳、712 项 GPUI 主程序和 35 项 Tauri 库测试。下列单跑项不重复计入工作区数字 |
| `cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 默认能力构建通过。Tauri 的下载快照、取消与事件恢复，GPUI 的启动恢复、响应头超时后重试、完整性优先均通过 |
| `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-model -p yezi-desktop --lib -- transfer:: github::detail_fetch digest:: downloader_ installer::download::` | 64 通过、1 忽略另跑。固定直连与镜像、302、无长度、截断、超长、部分响应、摘要缺失、冲突、取不到、实测不符、只读写失败和末块取消重试 |
| `python scripts/test-offline-https-manual-archive.py`、`python apps/mobile/tests/https_download.py` | 两项分别通过。桌面 4 次回环请求。移动 7 次回环请求，覆盖实测不符、包名不符、上游无摘要、核验中同长度替换、换 Release、在核验中取消和成功重试。迟到的旧读取器无法交付。重启后换 Release 或改文件均不能通过核心复核 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build`、`python -B scripts/test-release-corpus.py` | 依赖树无 yezi-desktop、yezi-plugins、yezi-scanner、gpui、rfd、openssl-sys。资产语料 4 项通过 |

### 交接边界

- 03、04 入口按浏览器回放和核心固定数据验证。工作区测试 `apk_keys_follow_the_official_mapping_even_with_an_unchanged_release` 用广场清单与应用、安装、广场、合集深链解析结果验证同一包名证据。后续页面未接入，不计作这些页面端到端通过。
- 未提供官方摘要时记录实测值和 `completed_unverified`，后续须单独确认。声明存在但暂时无法核实或多条声明冲突时阻止传输，刷新详情后重新选择。实测不符时删除文件。摘要相符仍然核对实际包名、分包、签名信息、系统版本和 ABI。
- 后续按尝试标识调用核心 `recheck_apk` 复核当前凭据、设备和私有文件。签名指纹仅描述当前归档，未比对已装版本。ELF 头检查不证明代码可加载运行。本阶段没有安装器调用、后台服务、对外提交或发布。
- 没有获准使用的隔离 ARM64 真机。未测 API 24、物理满盘、TalkBack 语音、macOS/Linux 原生桌面、真实外网发行源、候选安装、正式签名和发布。空间不足用 StorageFull 注入，另有只读文件、只读 SQLite 实际失败。59 个默认忽略项中仅按上表补跑桌面与移动 HTTPS、GPUI 分仓确认，其余未执行。
