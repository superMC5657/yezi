# 055 · 桌面插件宿主与运行时装卸

**目标**　同一份已发布的叶子可以发现、启用、停用和移除发布之后才出现的插件。用户正在看 README 时启用插件，当前页立即出现操作。停用后操作立即消失，原文、滚动位置和下载任务保留。

**状态**　待评审，GUI 重构完成后对照新入口实施。先用独立测试程序走通本地包，再接[插件市场](../056-plugin-market/spec.md)和[翻译与提炼](../057-text-plugins/spec.md)。三份规格可以独立评审。056、057 的开发都可从 055 的协议样例开始。

## 使用流程

1. 用户在插件管理入口选本地 ZIP。只检查清单和适配性，预览来源、版本、平台、请求的数据和原生代码风险。取消不安装、不执行。未验证的本地包须明确选择信任该文件。
2. 安装后可单独启用。叶子从清单注册命令，用户主动执行命令或请求读取动态设置选项时才启动独立进程。下次启动恢复启用状态，只读登记信息，不运行程序。目录里自行放入的文件不会自动获准。
3. 用户可取消任务、停用、更新或卸载。停用保留选项，卸载默认移除程序并询问是否清除该插件数据。新安装不继承旧信任。插件有故障时仍能从管理入口关闭它。

## 最小契约草案

每个平台一个 ZIP，根目录含 `plugin.toml` 和相对入口。以下是测试包的清单片段，正式字段和错误样例由 01 固定。

```toml
[plugin]
id = "example.echo"
name = "Echo"
version = "1.0.0"
protocol = 1
target = "x86_64-pc-windows-msvc"
entry = "bin/echo.exe"

[permissions]
content = ["readme"]
network = []

[[commands]]
id = "echo"
location = "app.readme.actions"
title = "回显正文"
```

以插件 ID 和局部命令 ID 共同寻址。第一版仅有 README 与更新日志两个固定位置、文本设置及只读结果。界面由两端原生渲染。进程之间使用 UTF-8 行分隔的 JSON-RPC 2.0，stdout 只传协议，stderr 限量处理。一次命令示意如下，初始化、取消和错误详见 01。

```json
{"jsonrpc":"2.0","id":7,"method":"command.execute","params":{"command":"echo","source":"readme","text":"# Demo","locale":"zh-CN"}}
{"jsonrpc":"2.0","id":7,"result":{"type":"text","content":"# Demo"}}
```

## 工单与顺序

| 开发项 | 落点 | 前置 |
| --- | --- | --- |
| [01 固定清单、通信样例与信任边界](issues/01-protocol.md) | 协议与架构 | GUI 重构完成 |
| [02 实现本地安装、版本切换与卸载](issues/02-packages.md) | yezi-desktop 与持久化 | 01 |
| [03 按需启动进程并处理超时和取消](issues/03-process.md) | yezi-desktop | 01 |
| [04 统一注册表、授权、正文选择与事件](issues/04-core.md) | yezi-core | 02、03 |
| [05 接入插件管理和两处正文操作](issues/05-shells.md) | Tauri、GPUI、Demo | 04 |
| [06 用独立测试包验证热装卸](issues/06-acceptance.md) | 双端集成 | 05 |

## 实现边界

- 叶子只提供通用命令、动态选项、正文授权和结果展示。首批插件所需的 Magpie 网关由插件工程接入。叶子不探测网关、不管理模型连接和上游密钥、不增加模型代理设置。无 Magpie 时仍能使用宿主和其他插件。

- 遵循[双薄壳约定](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md)。桌面进程与文件管理放在 `yezi-desktop`，共享调用经 [services 与 facade](../../crates/yezi-core/src/services/facades.rs) 暴露。纯协议不依赖桌面框架。壳层只处理交互、视图状态与事件桥接。
- 叶子的 Cargo 依赖只涉及宿主和通用协议。具体插件在独立工程中构建，主程序不引用插件 crate、程序名、下载地址或 Tauri `externalBin` 列表。禁止以插件 ID 特判两款自研插件。
- [ADR-0020](../../docs/adr/0020-token-plaintext-risk-acceptance.md) 接受同用户进程读取本地凭据的风险。引入外部可执行程序会扩大暴露面，01 要重新评估并记录决策。清单控制叶子主动提供的能力，无法约束普通同用户进程自行读文件或联网。签名用于核对来源。两者都不能替代系统沙箱。
- 首版不接管安装器、托管源、数据库、任意脚本、网页注入或后台订阅。不在本阶段引入 WASM、通用页面描述语言或常驻守护程序。

## 交付验收

先构建一次两端，再在独立目录构建一个未知 ID 的测试包。两端以原二进制完成安装、启用、调用、取消、停用、升级、卸载及重启复查。验收记录列出构建标识、平台、故障样例和未测项。未装插件、全部闲置和插件崩溃三种情况均可正常浏览、下载与安装应用。
