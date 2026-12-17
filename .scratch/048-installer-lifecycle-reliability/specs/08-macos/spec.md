# 048 / S08 · macOS 应用包、PKG 与独立程序

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

外部应用可以经正常扫描首次绑定，并保留产品身份、用户命名、签名和 Framework 结构。系统安装包与独立工具分别核实。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [27 · 统一 macOS 应用包导入、首次绑定和 plist 解析](issues/27-mac-import.md) | 无 | P1-09 · 从真实扫描到首次绑定和再次更新，内部入口正确归一到应用包。 |
| [28 · 通过稳定产品身份核对 macOS 原位替换](issues/28-mac-product.md) | [27](issues/27-mac-import.md) | P1-10 · 同名不同标识的应用包无法覆盖原件，改名同产品保留原位置。 |
| [29 · 保留 macOS 应用包归档中的合法 Framework 链接](issues/29-mac-framework-links.md) | 无 | P1-11 · 归档安装后内部 Framework 链接可解析，越界链接不会写出目标。 |
| [30 · 使用 macOS 原生安装证据核对 PKG 结果](issues/30-mac-pkg.md) | [16](../05-selection-results/issues/16-external-outcome.md)（S05）、[27](issues/27-mac-import.md) | P2-04 · PKG 新装可发现，取消和无变化可区分。 |
| [31 · 支持 macOS 独立命令和普通便携归档的完整生命周期](issues/31-mac-portable.md) | [17](../05-selection-results/issues/17-asset-compatibility.md)（S05）、[21](../06-linux-formats/issues/21-unix-permissions.md)（S06） | macOS 便携版 |

## 生产入口

`yezi-scanner/src/{macos,executable}.rs`、`services/scanner.rs`、`installer/{bundle,tools,portable,single_file,engine}.rs` 与 `platform/macos.rs`。

## 实施顺序与边界

1. 27 从真实导入参数识别应用包根和主要入口。核对 XML 和二进制 plist，兼容保存内部程序路径的旧记录。28 据此比较产品标识及可验证的发布者，保留改名同产品和正常未签名应用的正例。
2. 29 可独立验证解包、暂存复制和发布后的 Framework 链接。包内合法相对链接必须可用，越界、循环或损坏不能覆盖现有应用。归档规则不外溢到普通便携包。
3. 30 按系统包凭据和实际产品变化核对 PKG，不以 open 退出作为已安装的唯一证据。31 按可用 Mach-O 切片和私有库核对裸命令、普通归档与 Universal 程序。
4. 保留系统安全提示。对目录无权限、暂存失败和替换后恢复失败的情况，分别核实原件、备份与管理记录。

## 验收与交接

- **验证方式**　运行共享文件操作测试和 macOS 构建。记录两壳导入参数、Bundle 入口、启动目标和隔离执行结果。
- **完成条件**　逐单通过实施验收。经真实扫描导入的临时应用包能原位更新，同名不同产品无法覆盖。归档保留合法链接，PKG 不写入虚假新版本，命令和私有依赖的布局正确。实际加载、签名与 Installer.app 交互交给 37。外部应用不因更新获得移除权。
- **交接内容**　向 S10 的 37 交付应用包、签名和实际加载样本，注明哪些行为只通过了文件结构检查。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S09 · 双壳反馈、错误分类与可访问性](../09-feedback/spec.md)。
