# Issue 25 · 独立验证 Tauri 稳定通道自更新迁移

Status: needs-triage
Blocked by: 01, 15

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）。没有直接后续。

## 目标与复现输入

Tauri 稳定版与 GPUI 预览版复用核心自更新流程，保持独立发布通道。

## 生产入口

`crates/yezi-desktop/src/self_update/`、`crates/yezi-core/src/services/facades.rs`、`apps/tauri/src/components/ClientUpdateRow.tsx`、`apps/tauri/src-tauri/`、`apps/gpui/src/`、`.github/workflows/release-{tauri,gpui}.yml`。

## 实施范围

1. 对照两套发布清单、签名公钥、版本判定、镜像回退与各平台安装产物。经 Core 门面提供检查、下载、取消及重启，双壳使用同一路径。
2. Tauri 连接命令、进度与 Demo，补齐取消、Linux deb 手动提示、真实重启与错误恢复。保留 `createUpdaterArtifacts: true`。
3. 先验证 stable 产物与签名、升级及失败恢复的兼容性，再移除 `@tauri-apps/plugin-updater`、Rust 注册和废弃权限。环境不足时保留可用旧路径、记录缺项，不关闭工单。

## 实施验收清单

- [x] 使用固定清单和签名夹具验证 stable/preview 不串线、无更新、无效签名、网络失败、取消、重试与重启。不得用真实发布替代测试。
- [ ] Windows、macOS、Linux 安装流程分别有可复核的隔离验证，含 deb 手动分支。Tauri、GPUI、Web 与 Demo 通过，CI 产物契约保持。

## 边界与交付

独立提交并可单独回退。

## Comments

- **原路径与发布契约**（离线基线 144d03af，实施基线 e877ed7b）：Tauri 稳定版从 v* 的 latest-cn.json → latest.json 检查，原来由 updater 插件安装，没有取消按钮，并调用未注册的 process 插件重启。GPUI 预览版从固定预发布 tag gpui-preview-latest 的 latest-preview-cn.json → latest-preview.json 检查，原来直接调用 Desktop 层自更新。两个发布工作流均用同名签名 secret；Tauri 与 Core 内置公钥逐字相同。仓库已有真实 v0.2.4 清单的六个签名均为预哈希 minisign ED，Key ID 均为 52EBDD3CA19E54FC；官方安装包字节不在夹具中，Key ID 匹配不等于官方安装包验签通过。两条清单的产物仍是 Windows NSIS EXE、Linux AppImage（保留旧键别名）/deb、两个架构的 macOS .app.tar.gz；DMG 只在手动下载扩展字段中。未改工作流、公钥、插件注册/权限或 createUpdaterArtifacts: true。
- **当前行为**：Core 按实例通道选清单，并核对产物的仓库、release tag 和平台扩展名。两个通道共用公钥，签名本身并不独立证明发布通道。两壳接同一个实例门面；WebView 只提交 offer ID，无 URL、签名、公钥或执行路径入参。取消只在安装交接之前生效；取消或下载失败可重试。清单只回退同通道；镜像产物传输错误可重试同一签名的直连产物，错误签名不会回退至旧插件。非 AppImage 的 Linux 只落盘 deb，不自动安装或提权。GPUI 在 UI 循环后释放单实例资源，再拉起新副本。**Tauri 正式包默认仍走已有 updater 插件**，旧路重启使用 Tauri AppHandle 的原生重启入口；只有非默认 core-client-update 构建 feature 接入 Core 候选。普通 Web 不调用更新；Demo 完全在内存中模拟进度、取消、重试和重启。
- **隔离证据与限制**：Dot Cloud Linux 的回环夹具使用测试专用公钥和惰性 deb（无安装钩子、程序或待安装的文件），检查实际包头、取消/错 key 清缓存、下载目录落盘及字节一致。Linux 上还验证了 AppImage 替换、macOS 包布局替换与失败回滚算法、两套实际 NSIS 模板的参数契约，以及只运行临时惰性子进程的实际拉起。这不证明 FUSE、包管理器、原生 macOS/Windows 签名权限或已发布安装器升级。
- **已跑定向门禁**：Core 2/2、Desktop 自更新 18/18、Architecture 24/24，Core/Desktop 全 targets 严格 Clippy 通过。清理选定工作区产物再运行 Linux Rust MockIPC：Tauri 默认和候选 feature 各 1/1（不同 ELF，均确实发现并命中用例），GPUI 设置自更新 5/5；Tauri/GPUI 候选 feature 全 targets 严格 Clippy 通过。候选没有实例内 offer 时拒绝执行、取消或重启；默认返回 legacy，没有改用 Core 获取更新。普通 Web/Demo/IPC 边界等前端定向 18/18，TypeScript、普通正式包和 Demo 构建通过。
- **完整前端复验**：保持原超时和断言，单 worker 全套 173 文件、1894/1894 通过。前一并行轮 1892 通过、2 个既有 App.settings 懒加载等待超时；同一冻结树单独复跑该文件 5/5，随后原配置全套复跑通过。保留前一轮记录，不排除这两项。
- **18 组合浏览器**：在隔离 Chromium 回环页面实点首页 → 18 的冷懒加载设置 → 客户端更新。中/英四次正式包模拟 IPC 得到正确路线：默认先 check 再插件，候选只有 Core check。一次 Demo 真实交互完成检查、下载、取消、同一 offer 重试、模拟重启，并回到「已是最新版本」。五次均无 JavaScript 或脚本/样式加载错误，外部网络被禁。这些是浏览器生产构建和受控 IPC，不是原生 WebView 或生产发布服务。
- **暂不关闭**：仍需实际已签名 stable Windows NSIS、macOS arm64/x64 以及 Linux AppImage、既有正式 deb 的原生升级/失败恢复整链证据。保留稳定版旧路、原权限和 createUpdaterArtifacts。未发布、未访问实际发行站、未执行真实客户端安装器，也未重启用户设备。
- 兼容门禁实现提交（不代表原生签收）：`5216f0bf`。
