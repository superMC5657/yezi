# Issue 04: 便携目录与单文件升级/卸载容忍应用自修改

Status: resolved
Blocked by: 03

## 背景与痛点

047 引入并在 048 强化的 `protected.rs::Files::checked` 对 YeZi 便携目录实施了“零漂移”校验：
- 安装完成后把 `.yezi-manifest.json` 内每个文件的 `file_proof`（SHA-256 + 文件 ID + 创建时间 + 修改时间 + 属性）序列化存入数据库；
- 下次**升级或卸载**时，重算目录内每一个清单文件的完整 `file_proof`，只要有**任意一个文件被应用自己改写过**（例如便携软件更新了自身 `config.json`、`settings.ini`、日志、内置自动更新了二进制，或清理了某个自带文档），立即抛出 `"安装文件已变化，请核对目录"`，导致用户**既不能升级、也不能卸载**。
- 单文件应用（`single_file`）和外部便携目录（`ExternalDedicatedDir`）同样在被应用自更新或微调后因为 `file_proof` 失配而无法原地升级。

## 修改范围

- `crates/yezi-desktop/src/installer/protected.rs`
- `crates/yezi-desktop/src/installer/publication.rs`
- `crates/yezi-desktop/src/installer/portable.rs`
- `crates/yezi-desktop/src/installer/single_file.rs`
- `crates/yezi-desktop/src/installer/tools.rs`
- `crates/yezi-desktop/src/installer/inplace.rs`
- `crates/yezi-desktop/src/installer/engine.rs`
- `crates/yezi-desktop/src/installer/uninstall.rs`

## 实施要求

1. **便携目录安装与升级取消整树全量哈希，容忍文件演进（`YeziPortable` + `publication.rs`）**：
   - 简化 `publication.rs::tree_proof`：停止在每次安装/升级前对整个目录树逐个文件计算 `single_file::proof()` 全量 SHA-256（避免触发 50,000 节点 / 256MB 单文件上限和巨大 I/O 卡顿）；改为轻量目录边界与目标存在性检查 + 原子切换失败时自动回滚；
   - 升级前仅校验核心所有权边界：目录位于 YeZi 受管便携父目录下（`resolve_owned_portable_dirs` 命中）、目录自身不是符号链接/联接、无其他管理记录占用同一目录；
   - 不再因为 `.yezi-manifest.json` 中某些文件在运行期被修改或缺失而硬拒绝升级；
   - 保持 045 的用户数据保留机制：升级时保留不在旧清单中的用户新建文件/配置目录（以及常见用户配置数据），覆盖更新程序文件并刷新 `.yezi-manifest.json`。
2. **便携目录卸载务实化（`YeziPortable`）**：
   - 卸载 YeZi 自管便携目录时，不再要求目录内每个文件哈希与安装时完全一致；
   - 优先按 `.yezi-manifest.json` 列表（或受管目录安全校验后）直接清理属于应用的文件（卸载去隔离区详见 Issue 06）；若目录内剩余用户自建配置/数据文件，保留或明确在预览中告知用户，不因单文件变化而整单报错拒绝卸载；
   - 历史便携目录缺少 `file_proof` 但明确位于 YeZi 受管 `yezi-apps/<sanitized-id>` 且带 `.yezi-manifest.json` 时，允许用户确认后正常卸载。
3. **单文件与外部便携目录原地升级容忍自更新（含 `tools.rs` 简化）**：
   - 升级 `single_file` 或 `ExternalDedicatedDir` 时，只核实目标仍为合法常规本地文件/目录、不属于外部包管理器（Scoop/Homebrew/Flatpak/Snap/Nix）且无路径碰撞；
   - 简化 `tools.rs` 外部单文件绑定与升级校验（不再强要求 `exact()` 双重全量哈希 + `reject_local_runtime` 才允许升级），不再因目标二进制被软件内置更新器替换过（哈希变化）而拒绝对其执行原地升级；升级成功后刷新记录与备份回滚点；
   - **保持外部所有权底线**：外部单文件/外部目录原地升级后，依然保持 `external` 归属，不借由升级自动获得目录删除权。

## 验收标准

- [x] YeZi 便携目录安装后，模拟应用修改其自带的 `config.json` 或更新主程序文件，再次点击「更新」可顺利完成升级，且用户新增数据保留。
- [x] 上述被修改过的便携目录点击「卸载」，用户确认后可顺利完成卸载，不再报 `"安装文件已变化，请核对目录"`。
- [x] 单文件便携应用在外部被替换为新版本后，YeZi 再次执行原地升级可正常替换并保留原路径和文件名。
- [x] 外部包管理器目录（Scoop/Homebrew 等）与外部非自管目录的防删除保护依然全部生效。
- [x] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::portable installer::inplace installer::publication`。

## Comments

- 便携目录：`protected::Files::current` 取代 `Files::checked`。只核对目录边界（`<便携父目录>/<sanitized id>`、目录本身不是链接/联接、无其他记录占用），按当前 `.yezi-manifest.json` 取清单内现存普通文件的当前凭据；被应用删除或改成非普通文件的条目直接跳过，主程序不再必须在清单中。升级、卸载、终端入口（engine.rs 两处、uninstall.rs、tools.rs `verify_entry`）都走这条路径。
- 升级时新版本自带的文件一律以新版本为准；应用改写过、而新版本不再包含的清单文件（如改写过的默认配置）与未列入清单的用户内容一样保留。未列入清单的文件只用大小/修改时间/文件 ID 快照（`single_file::observe`），不再逐个全量哈希。
- `publication::tree_proof` 改为元数据指纹（名称、大小、修改时间、对象 ID），上限 1,000,000 个节点；不再一律拒绝 0x400 属性，链接/联接仍被拒绝。`portable::inventory` 同样放宽，上限 1,000,000。
- Windows 上 `single_file::checked_dir` 和 `is_safe_owned_dir_for_removal` 只要求目标目录本身不是重解析点，祖先目录可以是联接（迁移过的用户目录、挂载文件夹）。Unix 仍逐级不跟随链接检查。
- 无凭据的旧便携记录（`layout='unknown'`、`file_proof` 为空）仅当程序上方存在带 YeZi 清单的 `<sanitized id>` 目录时才进入目录卸载流程，仍需预览确认；没有清单的保持手动处理。
- 单文件：升级时替换绑定路径上当前存在的普通文件，不再要求它与上次凭据一致；移除了 `reject_local_runtime`/VC 运行库旁置检查（`tools::exact` 也不再做双重哈希）。外部单文件升级后仍为 `external`，不获得删除权；外部移除授权仍与授权时的文件凭据绑定。
- 外部专用目录覆盖更新本来就取当前主程序凭据；归档中与目录现有文件同名的非主程序文件仍拒绝覆盖（无权改动外部目录的其他文件），本工单未改。
- 新增回归：`e2e_yezi_portable_dir_updates_and_uninstalls_after_the_app_rewrites_its_own_files`、`e2e_receiptless_yezi_portable_dir_is_removed_from_its_own_manifest`；改写 `e2e_jbgit_single_exe_update_from_zip_in_shared_bin`（旁置运行库 + 自更新后仍可升级）、`e2e_single_file_rejects_layout_drift_and_ambiguous_archive_but_follows_self_updates`、`e2e_external_program_beside_a_private_runtime_binds_and_removes_only_itself`、`single_file_pe_with_runtime_imports_is_accepted_beside_its_runtime`。
- 验证：`cargo test -p yezi-desktop -p yezi-core --no-fail-fast` 全部通过（core 210、desktop 301，3 ignored）；clippy `-D warnings` 无告警。`blocking_io::cancelled_waiter_cannot_release_the_worker_lease_or_stage` 在一次全量运行中偶发失败、单独重跑通过，与本改动无关。
