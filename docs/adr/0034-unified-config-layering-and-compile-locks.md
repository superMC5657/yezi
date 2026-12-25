# ADR-0034: 统一配置分层、声明式编译期锁定与前后端同源

- **状态**: 已采纳
- **日期**: 2026-12-05
- **关联**: [ADR-0007](0007-open-manifest-catalog-and-configurable-ttl-cache.md), [ADR-0008](0008-outbound-proxy-oauth-hardening-and-settings-restructure.md), [ADR-0009](0009-catalog-manifest-repository-decoupling.md), [ADR-0011](0011-doforce-trends-aggregator-exception.md), [ADR-0018](0018-license-gate-configurable.md), [ADR-0029](0029-launchpad-social-discovery-and-isolated-manifest.md)

## 背景

仓库内置的 `config/yezi.toml` 是项目级超参、外部源地址与日志配额的单一数据源（SSOT）。其中的 `[compile_locks]` 声明编译期锁定的段或字段，未锁定的值允许通过外部 `yezi.toml` 校验覆写。

## 决策

### 1. 声明式编译期锁定（`[compile_locks]`）

1. **`config/yezi.toml [compile_locks]`**：
   - `locked` 数组声明需要忽略外部 `yezi.toml` 覆写的段名或点分字段路径（如 `"license_gate"`、`"limits.icon_fetch.pool"`），亦支持 `"*"` 锁定全部配置。
   - `[compile_locks]` 段自身恒取编译期嵌入值，外部 `yezi.toml` 对本段的修改会被直接忽略并记录启动告警。
   - 默认锁定清单见 `config/yezi.toml` 的 `[compile_locks].locked`，`crates/yezi-net/src/config/tests.rs` 单测校验锁定清单中的每条路径均真实存在于 `ProjectConfig` 结构树中。
   - `catalog.submit_issue_url` 不在默认锁定清单中，支持用户通过外部 `yezi.toml` 覆写（仍受 `sanitize_external_overrides` 的 `https://` 与无凭据校验）。

2. **外部覆写与防呆兜底（fail-closed）**：
   - 先查可执行文件同目录，再查用户数据目录。每个目录优先读取 `yezi.toml`，仅在缺失时兼容 `config.toml`。启动时，默认用户数据目录若只有 `config.toml`，则原样重命名为 `yezi.toml`；若两者都缺失，则在该目录根部生成 `yezi.toml` 模板。模板的段头直接生效，字段全是注释，启用一项只需去掉一处注释符。安装目录中的文件只读。
   - 已有的 `yezi.toml` 在启动时补入当前版本可覆写而文件里没有的字段，连同说明以注释形式写在所属段的末尾；没有该段时连同段头加在文件末尾；用内联表或点分键写过的段不能再加段头，跳过不补。锁定的字段不补。补成注释而不是赋值，是为了让用户没改过的项继续跟随默认值。已有注释里的默认值可能是旧版本的，因为无法区分它是模板写入的还是用户暂时停用的设置。
   - 旧模板把段头也写成注释，启动时去掉这些段头的注释符；会改变现有设置的段头保持注释。段头全部生效后，文件开头的旧说明换成当前说明。除此之外不改动、不删除已有内容。
   - 补入前后解析出的设置必须一致（空段不算设置），否则放弃。格式有误、非 UTF-8、只读或存在多个硬链接的文件保持原样。保留符号链接，只对符合条件的目标文件补全。
   - 设置页面可编辑的偏好只由 SQLite 管理，不写入项目基线或新建的覆写模板。两端设置中的下载镜像、附加清单分别对应 `active_mirror`、`catalog_source_urls`；`catalog.default_source_url` 单独控制主清单，显式留空即关闭（见 ADR-0009）。
   - `runtime.strict_errors` 与 `cache` 下的 `detail_ttl_minutes`、`asset_max_mb`、`asset_max_files` 没有设置页编辑控件，保留 TOML 默认值；已有 SQLite 覆写仍然生效。
   - 旧文件中的 `catalog.local_path` 按未知键忽略，不影响其余有效配置。离线种子只用随包清单，显式添加的本地源仍可正常同步。
   - 外部可覆写字段按规则校验：`doforce_url` 仅接受合法 `https://` 域名（拒绝明文 HTTP、内嵌凭据与裸 IP）；各官网/投稿 URL 仅接受无空白 `https://`；仓库坐标须为 `owner/repo`；`logging` 配额须大于 0；`license_gate` 若出现开启但白名单无有效条目则安全回退编译期基线（外部文件不会触发启动 panic）。

3. **独立接管项（不迁入 `config/yezi.toml`）**：
   - `tauri.conf.json` 中的 `plugins.updater`（由 Tauri 构建与签名流程接管）、第三方平台标准端点（`api.github.com`、`github.com`、`cdn.simpleicons.org`、`img.shields.io`）、内部算法超参及数据库内部缓存表上限。

### 2. 前后端同源与运行期同步

- 前端通过 `apps/tauri/src/config/projectConfig.ts` 直接解析 `../../../../config/yezi.toml?raw` 生成编译期配置快照 `PROJECT_CONFIG`（零依赖 `services/api/client.ts`，保证演示站 mock 图谱与测试隔离）。
- `[layout]` 另由 `apps/tauri/vite.layout.ts` 在构建时写入样式，运行期无法替换，因此整段锁定；含义见[页面布局](../guides/layout.md)。
- 后端提供只读命令 `get_runtime_config`，前端启动时拉取并经 `applyRuntimeConfigOverride` 同步运行期生效字段；各消费点通过运行期 getter 读取，确保在 `config/yezi.toml` 解锁并由外部文件覆写后前后端行为保持一致。

## 后果

- **正面**：编译期锁定范围完全配置化，可在 `config/yezi.toml` 中按段或细粒度字段灵活收紧或放开，无需改动 Rust 锁定逻辑；同时保持零硬编码与外部输入的 fail-closed 安全性。
- **中性**：`config/yezi.toml` 作为前后端构建共同输入，新增配置段或路径须在 `crates/yezi-net/src/config/` 与 `apps/tauri/src/config/projectConfig.ts` 同步覆盖并由各自单测锁定。
