# Issue 20 · 在替换 AppImage 前验证处理器架构

Status: resolved
Blocked by: none

[S06 · Linux AppImage、便携版与 RPM](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-08**。没有直接前置。直接后续为 [38](../../10-native/issues/38-linux-formats.md)。原生验证见 [38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

在 x86_64 上提供唯一 aarch64 资产，ELF e_machine=183。旧逻辑校验 SHA-256 后仍替换文件。

## 生产入口

- `crates/yezi-assets/src/rank.rs:140`
- `installer/{plan.rs:982,platform/linux.rs:229,platform/linux.rs:307,tools.rs:653}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 自动选择时排除已知不兼容架构，显式选择同样受最终校验。根据 ELF 字节序、类别、文件类型和 e_machine 核对实际文件。
2. 未标注、通用或名称不可靠的资产，以真实兼容结果为准。安装与外部更新都在移动旧件前完成检查。
3. 使用有效 ELF 样本替代仅满足 magic 的正例，保留原位路径、备份、失败恢复及用户执行权限的预期。

## 实施验收清单

- [x] 交叉覆盖 x86_64、aarch64、名称与内容冲突、错误字节序、截断文件和架构未标注的有效包。错误资产不能移动旧文件或改变版本。
- [x] 在自管和已合法绑定的外部路径分别运行。新旧 SHA、权限、安装实例和备份可核对。
- [x] 注入备份后发布失败，旧件恢复且相邻文件不变。真正可运行的原生 AppImage 留给 38 验收。

## 边界与交付

与 19 可以独立测试，合并后联合跑外部更新用例。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux：下载文件与绑定预览读取 ELF 分类、机器、字节序、有效头和可执行 PT_LOAD 范围，在变更目标前拒绝不兼容的数据。定向 appimage 测试 7/7，通过 x86_64/aarch64 头兼容性对照、截断/字节序、外部绑定及自管文件/备份路径。样本为本机普通 ELF 加格式标记；没有启动真实 AppImage，未做原生异架构/故障恢复验收。

- [x] 分项核验：Linux 样本实测 ELF 结构、目标架构及正常 AppImage 安装路径；临时文件落盘并检查执行权限。未启动真实 AppImage/FUSE。

- [x] Linux Desktop AppImage 8/8。普通 I/O 错误在原件已移至备份后模拟，真实还原旧字节及 0750 权限，没有改动同目录用户配置；原生 AppImage 启动由 38 验收。

- [x] 联合复验：Desktop 对两个 CPU、错误字节序和截断头逐项检查；Core 自管与已绑定外部实例走本地发布、下载、更新与 SQLite，覆盖文件名与 CPU 冲突及不带架构名的合法资产。断言新旧 SHA、权限、实例、备份和邻居；自管失败保留旧版本。这里没有将构造的 ELF 当作实际 FUSE 启动。
