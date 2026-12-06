# Issue 05: 纯 Rust 客户端自更新（`yezi_core::self_update`）

Status: ready-for-agent
Blocked by: 02

## Summary

在 `crates/yezi-core/src/self_update/` 实现不依赖 `tauri-plugin-updater` 的自更新引擎：兼容既有 `latest*.json` 清单 Schema 与 minisign 公钥（Tauri 签名密钥原样复用）、按 `[app].channel` 选择清单、流式下载与零信任验签、三平台安装交接，为设置页 `ClientUpdateRow` 提供后端。

## Scope

- Allowed to modify:
  - `crates/yezi-core/Cargo.toml`（`minisign-verify`、`base64`）
  - `crates/yezi-core/src/self_update/**`（`mod.rs`、`manifest.rs`、`verify.rs`、`install.rs`、`tests.rs`）
  - `crates/yezi-core/src/config/schema.rs`、`config.toml`（`[updater]` 段，纳入 `[compile_locks]`）
  - `crates/yezi-core/src/lib.rs`
- Do not modify:
  - `crates/yezi-gpui/**`

## Implementation Details

1. **配置（`config.toml` `[updater]`，compile-locked）**：
   - `pubkey`：取自 `parity-ledger.md`「Tauri 配置快照」中的 `plugins.updater.pubkey`（base64 编码的 minisign 公钥文本）；
   - `endpoints_stable = [<gh-proxy>/latest-cn.json, <github>/latest.json]`（与基线顺序一致），`endpoints_preview = [<gh-proxy>/latest-preview-cn.json, <github>/latest-preview.json]`；按 `[app].channel` 选择。
2. **清单（`manifest.rs`）**：
   - Schema：`version`（SemVer，允许前缀 `v`）、`notes`、`pub_date`、`platforms: HashMap<String, { url, signature }>`；
   - 平台键：`windows-x86_64`、`darwin-aarch64`、`darwin-x86_64`、Linux 存在 `APPIMAGE` 环境变量时 `linux-x86_64-appimage` → `linux-x86_64`，否则 `linux-x86_64-deb`；
   - 经 `forge::http` 代理感知客户端按端点顺序拉取（ADR-0025 超时与镜像规则），任一端点失败尝试下一端点；`remote > CARGO_PKG_VERSION` 才返回 `Some(PendingClientUpdate)`。
3. **下载与验签（`verify.rs`）**：
   - 下载至 `<data_dir>/cache/self-update/`，回调 `ClientUpdateProgress { downloaded, total: Option<u64> }`，支持取消；
   - `pubkey`：base64 解码得到 minisign 公钥文本 → `PublicKey::decode`；`signature`：base64 解码得到 minisign 签名文本 → `Signature::decode`（与 Tauri `.sig` 格式一致）；
   - 验签失败删除临时文件并返回 `SelfUpdateError::SignatureInvalid`，不进入安装。
4. **安装交接（`install.rs`）**：
   - Windows：分离进程启动 NSIS 安装包（`/P` 被动升级模式，参数集与 Group 6 Issue 01 的安装器约定一致），返回 `InstallOutcome::InstallerLaunched`，上层退出进程；
   - macOS：在 `.app` 同卷解压 `.app.tar.gz`，备份后原子替换当前 bundle，失败回滚并返回可定位的错误，成功返回 `ReadyToRestart`；
   - Linux：AppImage 同文件系统写临时文件、`0o755`、原子 `rename` 覆盖 `$APPIMAGE`；`.deb` 落盘至下载目录并返回 `ManualInstallRequired(path)`；
   - `relaunch_current_app()`。

## Acceptance Criteria

- [ ] 外部 `config.toml` 覆写 `updater.pubkey` / `updater.endpoints_*` 被 `override_guard` 拒绝并记录告警。
- [ ] 本地 `TcpListener` 桩 + 测试 minisign 密钥对（测试内用 `minisign` crate 生成，作为 dev-dependency）覆盖：首端点失败回退次端点；`<= current` 无更新、`> current` 有更新；合法签名通过并回报进度；篡改 1 字节或错签阻断且临时目录零残留；平台键映射（Windows / macOS arm64 & x64 / Linux AppImage & deb）；`preview` 与 `stable` 通道选择不同端点。
- [ ] 用 `gpui-baseline` 时期真实发布的一个 `latest.json` + `.sig` 作为夹具，验证基线公钥可验签（证明 Tauri 签名格式兼容）。
- [ ] `cargo test -p yezi-core self_update` 与 `cargo clippy --workspace --all-targets -- -D warnings` 通过。
