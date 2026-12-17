# Issue 27 · 统一 macOS 应用包导入、首次绑定和 plist 解析

Status: ready-for-agent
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

- [ ] 实际扫描生成的候选经 Tauri 与 GPUI 导入参数进入 Core。XML 和二进制 Info.plist 均能从主程序定位到正确 bundle 并获得仅更新绑定。
- [ ] 覆盖改名的外部根、嵌套 helper、非主程序路径、旧记录、只读父目录和外部包管理器管理目录，错误目标无写入。
- [ ] 同名合法版本完成首次绑定和再次原位更新，外部记录不获得卸载权限。

## 边界与交付

跨名称的新旧产品连续性由 28 验收。不要以手工构造正确 bundle 根跳过导入。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
