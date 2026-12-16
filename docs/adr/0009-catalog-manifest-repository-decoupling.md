# ADR-0009: 独立生态清单仓库与客户端运行时引擎解耦

- **状态**: Accepted
- **日期**: 2026-09-10
- **决策者**: 架构团队与用户共同裁决

## 上下文

客户端应用引擎与社区应用生态数据（`catalog.json`）职责不同：
1. **职责边界清晰**：`yezi` 聚焦 Tauri 2 + Rust + React 客户端运行时引擎，`catalog.json` 则承载持续更新的开源应用列表与保鲜 CI，分仓维护可避免数据刷新提交干扰客户端代码演进轨迹。
2. **降低社区投稿门槛**：外部贡献者可直接向数据仓库提交 PR 收录应用与格式校验，与客户端工程发版周期解耦（类似 Homebrew、Scoop、Winget、F-Droid 的引擎/清单分立实践）。

## 决策

1. **独立生态数据仓库（`yezi-catalog`）**：
   - 使用独立生态清单数据仓库 `superMC5657/yezi-catalog`；
   - 生态仓库独立管理 `catalog.json`、保鲜定时任务 CI、PR 准入格式自动化校验流与社区贡献规范（`CONTRIBUTING.md`）。

2. **客户端离线种子兜底（Offline Seed Fallback）**：
   - 客户端仓库维护随包打包的 `assets/data/catalog.json` 离线种子；
   - 确保初次安装、弱网或断网启动时能够 0 延迟展示精选应用列表，无白屏阻塞。

3. **客户端同步源与配置对齐**：
   - `config/yezi.toml` 中 `default_source_url` 指向 `https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json`；
   - `crates/yezi-net/src/config/` 内置兜底地址与 `config/yezi.toml` 同为该直连 URL（不带镜像前缀）；
   - `[catalog].default_source_url` 是主清单，按进程启动时的 TOML 解析。未写或注释继承内置地址，显式 `""` 关闭主清单，不加载种子或已撤销快照；`[launchpad]` 的同名字段独立。
   - 两端设置只编辑 SQLite `catalog_source_urls` 中的有序附加源。旧版自定义单源迁为首行，不把官方地址当成用户设置，已保存的空数组保持为空。
   - 每个来源独立保存最近一次成功的快照和 ETag。主清单优先，再按附加源顺序以规范应用 ID 去重；失败只保留本来源快照，删除来源立即重新计算可见条目。全部来源都关闭时视为空目录，不请求网络，也不动本地库、收藏或已安装记录。
   - 只有内置官方地址具备官方权限。自定义主清单和附加源不能自行声明认证、代替官方转正草稿或提供安装与扫描识别信息。

4. **清单 CI 归属隔离**：
   - 清单数据校验与定期保鲜 CI 运行于 `yezi-catalog` 仓库。
