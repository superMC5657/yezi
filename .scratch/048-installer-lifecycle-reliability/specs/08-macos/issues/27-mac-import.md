# Issue 27 · 统一 macOS 应用包导入、首次绑定和 plist 解析

Status: verified-in-isolated-runtime
Blocked by: none

[S08 · macOS 应用包、PKG 与独立程序](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-09**。没有直接前置。直接后续为 [28](28-mac-product.md)、[30](30-mac-pkg.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)。

## 目标与复现输入

扫描得到 Foo.app 与内部 Contents/MacOS/Foo，两个壳优先传入内部路径，绑定只认识 .app 根。二进制 plist 会使凭据核验失败。

## 生产入口

- `crates/yezi-scanner/src/{macos.rs:110,executable.rs:475}`
- `crates/yezi-core/src/services/scanner.rs:226`
- `installer/{bundle.rs:171,tools.rs:293,plan.rs:688,engine.rs:1240}`
- `apps/tauri/src/components/AppImportModal.tsx:70`
- `apps/gpui/src/modals/app_import/model.rs:48`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 共享扫描与导入链区分 bundle 根和主程序。用同一可靠解析方式读取 XML 与二进制 plist，验证 CFBundleExecutable 确实指向包内目标。
2. 对已有内部路径记录，只有身份和权限可核实才协调到根目录。支持标准应用根以及可按同级证据核实的用户位置，不能只截断字符串或无条件放开目录。
3. 导入、预览绑定、首次更新和后续更新采用同一对象。权限不够时在变更前解释具体原因，禁止另行复制第二份冒充更新。

## 实施验收清单

- [x] 实际扫描生成的候选经 Tauri 与 GPUI 导入参数进入 Core。XML 和二进制 Info.plist 均能从主程序定位到正确 bundle 并获得仅更新绑定。
- [x] 覆盖改名的外部根、嵌套 helper、非主程序路径、旧记录、只读父目录和外部包管理器管理目录，错误目标无写入。
- [x] 同名合法版本完成首次绑定和再次原位更新，外部记录不获得卸载权限。

## 边界与交付

跨名称的新旧产品连续性由 28 验收。不要以手工构造正确 bundle 根跳过导入。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

改用锁定版本的 plist 解析器处理 XML 与 binary；解析顶层字段，拒绝重复主程序键，扫描指向核实过的真实包内入口。macOS 的导入先核实名称与入口，再以包根获取锁并入库。用户 HOME 下明确绑定的外部应用允许安全同级原位更新，不扩展卸载根权限。Linux 临时目录测试：scanner macOS 4/4（含同一内容的真实 XML 和 bplist）、bundle 11/11（含二进制 plist 的主程序凭据、0644/0664）、Core 导入事务 5/5。既有内部路径记录可重新扫描导入，未执行 macOS 真实 UI、签名、旧库原生迁移。

- [x] 分项核验：在 Linux 临时目录验证 XML 和二进制 Info.plist、外部 bundle 根与嵌套可执行文件定位、只读回退。真实 macOS 双壳导入及再次更新待验。

- 已实跑 [实际扫描与主程序核实](../../../../../crates/yezi-scanner/src/macos.rs#L91) → [两壳共用入参](../../../../../crates/yezi-core/tests/fixtures/048_macos_import_request.json) → [Core 正常导入](../../../../../crates/yezi-core/src/services/scanner.rs#L343)。在共享 Core 用真实 XML 和 bplist 扫描，拒绝嵌套辅助包及非主程序；两个壳的原导入弹窗各自发送相同请求（5e911482 的 Core/GPUI 与 49ff50b2 的 Tauri）。374bcb02 的隔离文件树已验证两次外部改名包发布、SQLite 恢复台账、只读及包管理目录、同名邻居不动。新增 [公开仅更新预览](../../../../../crates/yezi-desktop/src/installer/tools.rs#L356) → 确认 → 两次环回归档更新 → SQLite 重开由 [完整公开调用回归](../../../../../crates/yezi-desktop/src/installer/bundle.rs#L931) 覆盖，不预置绑定凭据，已在固定候选 00cc7549 通过。原生签名和系统应用根权限留给 37。
