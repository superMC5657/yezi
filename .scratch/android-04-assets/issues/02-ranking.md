# Android 04-02 · 实现 Android 候选选择

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [04-01](01-evidence.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核选包依据与不可用原因。

## 交付

在 yezi-assets 处理 Android 独立 APK 候选，在核心绑定有效发布仓和 ReleaseTarget。返回候选、排除原因、需用户选择的变体。

## 验收

- [x] 逐项回放本步样例，未知架构、拆分包和多渠道均不误选。
- [x] 有无可信包名映射分别测试。项目或发布仓变化时旧选择失效，未收录项目仍能浏览。
- [x] 旧缓存、在线详情和刷新路径一致。桌面选包与仅下载回放不变。

## Comments

### 2027-01-01 · 候选、发布凭据与桌面回归通过

基线 `cd90ddbc`，被测 `c997f6aa`，Windows x64 MSVC、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0。[验收记录](../evidence/README.md)。

- `cargo test --locked -p yezi-assets` 47 通过、1 默认忽略。只报 ARM64 不选 ARM32/x64，x86_64 缺专用包回退显式 universal，未知保持待检查。排除 AAB、APKS、XAPK、拆分、调试、辅助、校验及非 Android 文件，同级渠道无默认选项。058 桌面六种宿主配置的决策快照一致。
- `cargo test --locked -p yezi-core --lib catalog_detail::browse` 14 通过。固定 HTTP、SQLite 重开和强制刷新比对结果。SharedReleaseTarget、原始索引、设备与包名共同绑定选择。换项目、仓库、版本、同名 ID、摘要、设备或映射均不能沿用旧指纹，旧仓响应迟到不能恢复候选。官方快照、种子和明确核对的本地收录通过，草稿、附加源、冲突和未核对映射不授权。未收录可浏览。本机核对写入入口属于 15，本次只测试核对凭据契约。
- `cargo test --locked --workspace` 2,860 通过、0 失败、58 默认忽略，含来源指纹、桌面仅下载、删除后不得替换、取消、校验和架构守卫。fmt、工作区 clippy -D warnings、`cargo build --locked -p yezi-tauri -p yezi-gpui` 及 Tauri 前端 check、build 均过。前端 2,591 通过、1 跳过。未跑 macOS/Linux 原生宿主、真实远端或 CI，仅使用本机和隔离回放。

### 2027-01-01 · 候选和桌面合约复验通过

基线 `cd90ddbc`，交付 `13372fc9`，修复 `d0f7ccd7`、`9c32389f`。Windows 10 x64，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Vitest 3.2.7。[命令与失败回放](../evidence/review/README.md)。

- `cargo test --locked -p yezi-core --lib catalog_detail::browse` 第一轮 16 过，第二轮与资产测试合跑 18 过。覆盖固定 HTTP、SQLite 重开与刷新、来源变更与迟到、旧展示字段、同名替换、渠道、摘要及包名。修前重名歧义误报空，小分包也被报成无 APK。最终按过滤前数量与索引区分，缺失证据保守拒选。广场清单、合集与深链解析出的项目走同一缓存判断，误导描述及文件名不授权，映射变化、撤销后旧键无效。未实施后续页面或本地确认写入。
- `cargo test --locked --workspace` 最终 2,866 通过、0 失败、58 默认忽略，开发版 2,860 通过项无缺失。含 058 六宿主回放、桌面仅下载、29 项架构守卫；fmt、工作区 clippy -D warnings、`cargo build --locked -p yezi-tauri -p yezi-gpui` 通过。额外固定详情对照 GPUI 与 Tauri 的 Cumora、RustDesk 选择凭据一致。Tauri 补跑曾缺两份夹具、广场弹窗断言失败，补齐后 `pnpm --dir apps/tauri check` 2,592 全过。未跑 macOS/Linux 原生桌面、外网或远端 CI。
