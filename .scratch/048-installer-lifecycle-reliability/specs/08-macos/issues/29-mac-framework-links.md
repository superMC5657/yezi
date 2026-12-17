# Issue 29 · 保留 macOS 应用包归档中的合法 Framework 链接

Status: ready-for-agent
Blocked by: none

[S08 · macOS 应用包、PKG 与独立程序](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-11**。没有直接前置。直接后续为 [37](../../10-native/issues/37-mac-native.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)。

## 目标与复现输入

Bar.framework 中的 Versions/Current 指向 A，Bar 指向 Versions/Current/Bar。旧流程留下真实文件，却丢失两个链接。

## 生产入口

- `installer/{portable.rs:1073,portable.rs:1192,portable.rs:1267,platform/macos.rs:261,platform/macos.rs:307,bundle.rs:451}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 为应用包归档的解包、暂存复制和发布保持完整的内部链接及必要模式。验证每个链接在完整链解析后仍在目标应用包内，避免通过链接写文件。
2. 处理缺失目标、循环、绝对路径、越界和后续条目覆盖。无法安全重建时保留旧包并报告具体错误，不能静默丢失条目后宣布成功。
3. 普通便携包解压保护保持原行为，不因 macOS 框架需求放宽其他格式的权限。

## 实施验收清单

- [x] ZIP 和 tar.gz 的 Framework 案例解包、复制、发布后，两条链接都能沿原相对结构读取目标。
- [ ] 越界、循环和重复覆盖样本不能写出 staging 或覆盖现有应用。普通 ZIP、tar 与 DMG 路径无回归。
- [x] 交付供 37 在原生 macOS 加载与验签的应用包样例。在共享逻辑中验证可检测的损坏不能记为已完成升级。

## 边界与交付

共享文件测试覆盖结构，本机签名和动态加载需 37 提供证据。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

ZIP 与 tar.gz 测试从真实归档解包、暂存并发布到独立目录，法定相对 Framework 链 Kit -> Versions/Current/Kit、Versions/Current -> A 均原样可读；保留成员执行位。文件写完后才创建链接，仅允许解析到同一应用包内已有目标；普通便携包沿用原策略。Linux 的 installer::platform::macos 10/10；没有运行 macOS 动态加载、DMG 挂载或原生签名验收。

- [x] 分项核验：Linux 隔离实测两种归档的正常 Framework 双跳链接在发布后可读且可执行权限保留。真实 macOS 加载、验签与挂载 DMG 待验。

- 供 37 的 `scripts/test-macos-framework-archive.sh` 从 C 源码生成调用 Kit.framework 的正常应用，夹具内签名；ZIP/tar.gz 都走同一实际解包发布入口，再逐一 codesign --verify --deep --strict 并检查私有库返回 42。Debian 只检查 sh 语法；没有运行原生签名或启程。

- 374bcb02 通过 [普通损坏 Framework 链回归](../../../../../crates/yezi-desktop/src/installer/platform/macos.rs#L634)：ZIP 漏带链接引用的版本时实际解包返回错误，原应用字节及文件列表不变，不登记完成。此前 ZIP/tar 合法双跳继续通过。可用现有 [macOS 原生 Framework 脚本](../../../../../scripts/test-macos-framework-archive.sh) 准备可加载、可验签的原生夹具，Linux 未运行此脚本与 DMG 挂载。

- 固定 ef137f52 实测 `malformed_framework_tar_preserves_published_bundle_and_neighbor`：普通包内版本别名循环、同一版本入口打包两次都在发布前诊断拒绝；旧应用及邻居按字节保留。路径与内部链接限制以静态检查和现有归档保护为界，不把隔离可证的结果计作实际 hdiutil/Loader。

### 分项证据与目标机复测（不改变上方原始验收项）

- [x] 常规打包遗漏、包内循环或重复资源入口在解包期间拒绝，旧应用及邻居不变；合法 ZIP / tar 路径继续通过。
- [ ] 由 37 原生复核 DMG 只读挂载、应用包链接不离开自身目录及发布后的实际加载。Linux 已保留通用归档路径边界回归，不宣称完成这项 DMG 验证。

**最终隔离验收。** 实际发布入口用已拷好的 DMG 树作为唯一替代：普通版本符号链接及指向目录的 `A/.` 成功；断链或把常规文件声明为目录都在替换前拒绝，原应用和邻居保持原字节。ZIP、tar 的解包与发布为实际文件；没有真实 hdiutil 只读挂载，第二整格保守留待 37。
