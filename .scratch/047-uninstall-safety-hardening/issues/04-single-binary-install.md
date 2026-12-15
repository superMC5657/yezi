# Issue 04 · 识别裸二进制与压缩包，支持安全的单文件安装

Status: ready-for-agent
Blocked by: 03

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

需求来自单文件应用生命周期，验收样例见规格第 3 节。

## 目标

新装 jbgit、Herdr 等工具时，用户能够预览程序名、架构、安装形态和最终位置。静态识别独立主程序、需配套运行库的目录和真正的安装器。

## 入口与实施

1. 对照 `crates/yezi-assets/src/{single,context}.rs`、`crates/yezi-desktop/src/installer/{plan,pe_sniff,engine,portable,inplace,paths}.rs`、`crates/yezi-model/src/path_utils.rs`、`crates/yezi-core/src/services/installer_install.rs`。保留下载前选包与下载后静态复核。不同平台使用当前主机支持的 OS 和架构，不能仅以名字、体积或 CUI 标记断定独立性。
2. 支持裸 Windows EXE、无扩展名 Unix 程序以及 ZIP、受支持 Tarball 内的独立程序。安全解包至受控暂存位置，处理唯一顶层目录、危险路径、链接、设备名称、大小写碰撞和解压预算。枚举错误必须保留为错误。含 DLL、ConPTY、资源目录、必需脚本或无法确认用途的旁文件，禁止自动抽取单文件。多个候选同名或同等匹配时禁止取第一项。
3. jbgit 夹具同时包含 README 与 LICENSE。主程序可独立部署，必要许可材料保存在专属位置，不能将文档丢入共享 bin。Herdr Windows 夹具保留运行库，Unix 夹具清洗平台与架构后缀并设置可执行权限。用户选了单文件路径后若检测为目录布局，展示变更并重新选择，不擅自改变安装位置。
4. 默认沿用 YeZi 的专属位置。允许两个壳指定共享目录和安全目标名。防止穿越、绝对文件名、保留名、危险卷、链接与覆盖现存文件。校验文件已存在和提交瞬间目标被抢占两种情况。禁止在用户共享目录写入长期管理文件。
5. 新建文件与记录使用 02、03 的实例和操作机制。记录安装来源、最终名称、落盘文件 ID 与哈希、下载资产哈希、权限及启动方式。保留官方校验与未校验批准流程。失败只撤回本次新建且仍能核实的对象。盘点重新发现时优先原有身份，无凭据不得获得删除权。

## 验收

- [ ] 裸程序、带文档的单程序包、多文件运行包、含歧义依赖的包、真正安装器分别进入预期策略。使用不同名称验证规则通用性，无仓库名特判。
- [ ] 双端可预览最终路径并选择自定义名称。初装后重启盘点仍找到同一个文件，无重复安装或误建桌面快捷方式。
- [ ] 错架构、损坏包、校验和不符、取消、权限拒绝、目标冲突及持久化失败时，原有文件与兄弟工具保持逐字节一致。新建目标有明确回滚或恢复结果。
- [ ] 在 `installer_e2e_tests.rs` 使用本地构建资产服务穿过选择、下载、检查、落盘、持久化与重读，不能只断言 `AssetKind`。

## Comments

- Linux Dot，离线合成夹具：新增 `e2e_single_file_fresh_zip_in_shared_bin`。修复前断言实际落点为 `bin/acme-tool/tool.exe`，而非选择的 `bin/jg.exe`；修复后读回独立 SQLite 连接，核对下载 SHA、程序 SHA、布局、归属和相邻文件。另有合成 ELF 的默认命名、执行权限和错误架构用例。所有程序只静态解析，不运行。
- `cargo test --offline --locked -p yezi-core --lib -- e2e_single_file e2e_jbgit e2e_concurrent_install_lock e2e_post_download_plan_rejection e2e_format_mismatch_external_single_binary e2e_external_pm_scoop_and_homebrew_blocked`：10 通过，0 失败。未在原生 Windows 或 macOS 测试；动态运行时加载的隐式依赖不能由静态检查穷尽。双壳及平台验收另计。
- `cargo test --offline --locked -p yezi-desktop --lib -- installer::inplace installer::plan installer::approval installer::portable`：51 项通过；`cargo test --offline --locked -p yezi-desktop --lib installer::single_file`：预览冲突、保留名、硬链接和链接祖先 2 项通过。
