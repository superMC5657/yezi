# 055 · 独立插件子系统与共享 Bun 宿主

**首版第一阶段 · Windows x64 本地验收通过**　[验收证据与未测范围](acceptance.md)。　先用两个未知 ID 的本地包验证从编写到卸载的完整流程。每个叶子客户端按需启动一个受管 Bun Sidecar。插件只使用 TypeScript SDK，所有插件共用一个宿主。安装、升级和移除不需要重编或重启叶子。

[056](../056-text-plugins/spec.md) 用公开 SDK 实现两款官方插件和离线发现。首版提供随附包和本地 ZIP 两种安装来源。第三方在线市场独立排期，首版无需远程索引、市场签名服务或发布者账户。

## 职责和依赖

```text
Tauri / GPUI → yezi-core → yezi-plugins → yezi-model、yezi-net
                                │
                          受管 Bun + host.js
                        ┌───────┴───────┐
                     插件 A 模块      插件 B 模块
```

| 落点 | 唯一职责 |
| --- | --- |
| `crates/yezi-plugins/src/` | 桌面层独立 crate，与 `yezi-desktop` 平级。管理 Bun、进程和通信、注册表、包事务、本地发现、插件设置、授权与请求生命周期。插件专有类型留在此处。 |
| `crates/yezi-plugins/host/` | 维护受控的 `host.ts`，构建为随客户端发布的 `host.js`。分派 SDK 调用，加载和释放模块，处理取消与错误。 |
| `packages/plugin-sdk/` | 提供 `@yezi/plugin-sdk` 的类型、开发样例、清单校验和打包工具。作者无需实现进程协议。 |
| `plugins/<name>/` | 官方插件用公开 SDK 独立构建。宿主无插件 ID 分支，Cargo 不引用具体插件。 |
| `yezi-core` | 创建和关闭插件服务，通过窄接口提供可信正文与会话变化，桥接事件，向两端暴露 `services/facades`。 |
| Tauri、GPUI、Demo | 两端各自处理视图与交互。Demo 只模拟接口和事件。 |

按 [ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md) 扩展桌面层和架构测试。`yezi-plugins` 不依赖 Core、应用数据库、安装器或 UI，不持有 `AppState`。仅跨域共用的纯 DTO 可放 `yezi-model`。两个壳只依赖 Core。禁止在 Core 内另设注册表、进程管理器或市场实现。

## 先验证宿主

在受支持的目标上先验证 Worker 终止、专用 IPC 和并发故障恢复。只有专用通道传送内部 JSON-RPC 2.0。stdout 和 stderr 都可能包含插件输出，仅按不可信诊断处理。插件开发者只使用 SDK。

每个活跃插件使用一个 Worker。优先取消并回收单个 Worker。终止请求返回后继续等待实际退出，超过上限则关闭共享宿主，明确结束所有在途请求，下一次用户操作才可重新启动。拒绝过期代次回包，不自动重放。原型未通过的目标不宣称支持，也不回退到逐插件进程。

## 作者与发布契约

模板以 `src/index.ts` 开发，可在本地目录调试和重新加载。每个 ID 和 SemVer 只交付一份跨平台 ZIP。包根含静态 `plugin.json`、自包含的 ESM `index.js`、说明和许可。预览只读取清单。最小清单如下。

```json
{
  "id": "example.echo",
  "name": "回显",
  "version": "1.0.0",
  "api": 1,
  "entry": "index.js",
  "permissions": { "content": ["readme"], "network": [] },
  "commands": [
    { "id": "echo", "location": "app.readme.actions", "title": "回显正文" }
  ],
  "settings": []
}
```

作者的 `src/index.ts` 使用 SDK 注册同名命令。

```ts
import { definePlugin } from "@yezi/plugin-sdk"

export default definePlugin({
  commands: {
    echo: async ({ text }) => ({ type: "text", content: text })
  }
})
```

构建时打包纯脚本依赖。运行时不安装依赖、不执行安装脚本，不支持原生入口或多语言 SDK。SDK 的 `api` 主版本与包版本和内部 IPC 版本独立。兼容新增项必须可选，破坏性变化提升主版本，旧宿主在安装前说明不兼容原因。

命令以插件 ID 和局部命令 ID 寻址。只开放 `app.readme.actions`、`app.changelog.actions` 两个位置。回调获得获准正文、来源、界面语言、插件设置、取消信号和有限的私有存储。结果限纯文本或受限 Markdown。设置支持文本、固定枚举和主动读取的动态枚举。读取选项不传正文。无任意 UI、后台订阅、密钥字段或数据库访问接口。

## 用户操作与信任

- **安装**　预检后核对来源、用途和运行风险，明确选择信任后才登记。默认停用，可主动启用。启动恢复、查看详情、安装和启用都不执行代码。按通道隔离数据和注册表。
- **运行**　首次主动读取选项或获准执行时才准备 Bun，展示体积、进度、取消和修复。已有可信版本可离线使用。所有策略及资源上限集中在 `config/yezi.toml`。
- **权限**　安装信任与交付正文分开。默认「仅本次」，用户也可选择「本次会话」或「始终允许」。后两项适用于当前账户下所有已核实公开的仓库，确认框须明示这一范围。按插件来源、ID、版本、包摘要、命令、正文类型、用途、数据去向及有效设置匹配授权。仍须用户主动触发。开发模式仅允许本次。
- **撤销**　主动撤销、停用、卸载、版本或设置变化、登出及会话失效均清除相关授权并取消任务。正常退出清除会话许可，持久选择仅在相同身份与范围内生效。取消无法收回已经发出的正文。结果只交给发起视图。
- **限制**　按 [ADR-0020](../../docs/adr/0020-token-plaintext-risk-acceptance.md) 明示插件以当前用户权限运行，可自行读写文件或联网。Worker 用于任务管理，无法保证系统权限或同进程数据隔离。只安装明确受信的代码。叶子不把正文、凭据和生成结果写入事件、诊断、备份或应用缓存。

## Core 正文判定表

| 用户选择 | 必须匹配的现有证据 | 缺证时 |
| --- | --- | --- |
| README 默认正文或语言变体 | 当前应用、源码仓明确公开的有效元数据、文种和对应缓存正文摘要 | 保留阅读与语言切换，禁用正文命令 |
| 同仓更新日志 | 已提交更新记录、有效发布仓明确公开的元数据、发布 ID、标签和当前日志摘要 | 仅显示原文，不用版本字符串替代发布凭据 |
| 独立发布仓的更新日志 | 核对应用与有效发布仓映射，再对发布仓独立核验上一行的证据 | 不从源码仓推断发布仓可见性 |
| 私有、未知、过期、冲突、当前会话不匹配 | 拒绝交付，旧缓存缺字段得到的 `is_private = false` 不能证明公开 | 不主动发起额外网络请求 |

Core 依 [ADR-0019](../../docs/adr/0019-asset-manual-cache-and-non-asset-auto-fetch.md) 复用可信缓存。在排队、准备运行时之后与返回结果之前复核。即使用户选择了持续允许，也不能跳过公开性检查。

## 工单与验收顺序

| 工单 | 前置 |
| --- | --- |
| [01 验证共享 Bun、独立通信和故障回收](issues/01-prototype.md) | 无 |
| [02 建立 yezi-plugins 和插件契约](issues/02-protocol.md) | 01 |
| [03 本地安装、升级与插件存储](issues/03-packages.md) | 02 |
| [04 受管 Bun 的安装、校验与修复](issues/04-bun.md) | 02 |
| [05 TypeScript SDK、开发模板与打包工具](issues/05-sdk.md) | 02 |
| [06 共享宿主、请求分派和故障恢复](issues/06-host.md) | 03、04、05 |
| [07 可信正文、可撤销授权与 Core 接入](issues/07-core.md) | 06 |
| [08 本地开发、重新加载和诊断](issues/08-dev.md) | 06 |
| [09 双端插件管理、权限和正文操作](issues/09-shells.md) | 07、08 |
| [10 固定客户端验收插件系统](issues/10-acceptance.md) | 09 |

先跑独立的 `cargo test -p yezi-plugins`，再以固定的双端构建验证未知插件和开发模式。发行目标需记录实测结果、未测项和故障恢复边界。
