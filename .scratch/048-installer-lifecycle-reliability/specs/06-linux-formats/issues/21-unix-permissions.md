# Issue 21 · 区分自然 umask、已有共享目录和安全 PATH 接入

Status: ready-for-agent
Blocked by: none

[S06 · Linux AppImage、便携版与 RPM](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-11**。没有直接前置。直接后续为 [22](22-linux-portable.md)、[31](../../08-macos/issues/31-mac-portable.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

在安全 HOME 下自然创建 .local/bin，umask 002 得到 0775 被拒绝，022 得到 0755 可用。原 fixture 强制 0700，只证明受控条件。

## 生产入口

- `installer/{terminal.rs:216,terminal.rs:440,terminal.rs:779,bundle.rs:89,bundle.rs:613,platform/linux.rs:371}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 新建由应用独占的目录时显式设置所需最小权限。对既有用户路径分别核查实际所有权、上级可写性和冲突。若当前目录不满足要求，优先检查 PATH 中已有的安全用户目录。
2. 在无安全目标时说明具体路径和原因，提供清晰可行的安全目录选择或修复后重试。不能静默 chmod 用户目录或放宽其他用户可写保护。无关安装不依赖 PATH 接入成败。
3. 保留明确权限 fixture，另以独立子进程测试自然 umask，避免进程级 umask 影响并发测试。区分可信 plist 和组可写 plist。

## 实施验收清单

- [ ] 分别在 002 和 022 下用自然创建的目录运行生产命令规划、添加、启动及移除。安全目录均正常，存在安全备选时可以完成，无备选时解释准确。
- [ ] 验证组可写 HOME、上级目录、符号链接、冲突与第三方既有命令都不被改动。检查操作前后实际权限。
- [ ] 核对 045 中新装 AppImage 的权限约定和当前 0700 落盘差异。验证更新不意外剥夺原有合法访问，且不引入组写或特权位。复测 bundle 0644/0664 两组行为。不要把独立的 PATH 失败当成 deb 安装失败。

## 边界与交付

这里的验收目标是用户有可完成的安全路径，不要求所有 0775 目录直接通过。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux：以两个独立 shell 子进程分别设置自然 umask 002/022，在测试 HOME 成功规划、注册、运行和撤销无副作用命令；002 使用私有 ~/bin 备选，022 使用首选。原目录模式原样保留。依据 045，新装 AppImage 为 0755，更新保留旧件合法分组/其他用户读取和执行权限，已验证 0750 更新，并保留原件备份。本项不宣称执行了 macOS 原生 plist 场景。

- [x] 分项核验：分别在 002/022 子进程中实测正常命令注册、执行和移除；验证 AppImage 新装 0755，更新保留原有 0750。
