# 用 TypeScript 编写本地插件

## 选择 SDK 主版本

两端使用同一份 ZIP。已验证的执行目标为 Windows x64，应用能否准备 Bun、用户是否授权及所需服务是否可用分别判断。安装、启用、设置页和预览都不会加载模块。

| 命令 | 清单与上下文 |
| --- | --- |
| `bun packages/plugin-sdk/create.ts ../tool --api=2` | API v2，正文使用 `ctx.input`，选项返回稳定值和名称 |
| `bun packages/plugin-sdk/create.ts ../local-echo` | API v1，命令保留顶层 `text` 和 `source`，选项返回字符串数组 |

独立模板中的 `@yezi/plugin-sdk` 与 `@yezi/plugin-sdk/testing` 指向所选版本。直接使用仓库包时，v2 通过 `@yezi/plugin-sdk/v2` 与 `@yezi/plugin-sdk/v2/testing` 导入。两个模板共用下文的安装、测试和构建步骤。

## v2 正文命令

[清单样例](../../tests/fixtures/plugins/content-v2.json)和[独立模板](../../packages/plugin-sdk/template-v2/src/index.ts)展示两种配置。一个包只声明一个主版本。每条命令都要写 `input`、`location` 和 `result`。按实际使用的输入、结果、动态选项和服务填写 `requires`，每个标识只写一次。未知字段、能力缺失或多报都会使预检失败。

| 位置 | 输入 | 结果 |
| --- | --- | --- |
| `app.readme.actions` | `content.readme` | `text` 或 `markdown` |
| `app.changelog.actions` | `content.changelog` | `text` 或 `markdown` |

`permissions.network` 为空或声明一个 `{kind:"loopback", service:"sample", host:"127.0.0.1"}`，后者要求 `network.loopback`。填写 `purpose`、`forwarding` 和 `paid`，明确说明回环服务是否可能继续转发或收费。地址限制只描述约定，运行的代码有当前用户的文件和网络权限。只安装信任的代码。

用途可同时提供 `purpose_en`。固定枚举可在 `option_labels` 中为已有值附加名称，例如 `{"auto":{"title":"跟随界面","title_en":"Follow app language"}}`。缺少名称时显示原值。回调、保存和授权都使用原始值。动态选项保留实际 ID。

1. `text`、`enum` 和 `boolean` 设置可设默认值。`dynamic` 不允许默认值，声明 `settings.dynamic`，并在 `options` 中实现同名函数。用户主动读取时返回 `{value,label}[]`，名称可重复，值必须唯一。空列表表示暂无可用选项。未选或已经失效的动态设置缺席，开关在回调中是布尔值。
2. 必填项设置 `required:true`。缺少必填值时，叶子引导用户进入设置。含必填动态项的插件必须提供 `preflight({command, settings, signal})`，按实际稳定值核实可用性。返回 `ready`、`configuration_required` 或 `service_unavailable`。检查只发生在用户同意执行之后，选项和检查都拿不到正文。
3. 叶子复核会话、授权和证据后才交付 `input`，含 `kind`、`text` 和 `source: {repo, language}`。检查和命令共用一个 `AbortSignal` 和超时预算。若服务或设置已变，在发送前停止，请用户重试。不得静默替换设置、重试请求或转发未经授权的数据。
4. 返回与声明一致的 `{type,content}`。两端保留 Markdown 源结构，以不可执行的文本展示并支持复制。错误用 [PluginError](../../packages/plugin-sdk/src/v2.ts) 的稳定类别，避免包含输入、设置与服务响应。永远不要把正文、凭据、选择或结果写入日志和偏好。

## v2 应用选择

从应用详情的「插件」按钮进入。选择命令放在 `app.detail.actions`，声明 `input.kind` 为 `catalog.selection`。范围必须满足 `2 ≤ min ≤ max ≤ 4`，当前应用固定为第一项。目录包不能混入正文命令、网络目标、转发或费用。每次交付都需要用户确认，开发实例和本地安装使用同一套字段约束。

| 样例 | 清单 | 源码 | 交付字段 | 结果 |
| --- | --- | --- | --- | --- |
| 对比应用 | [selection-v2.json](../../tests/fixtures/plugins/selection-v2.json) | [selection-v2.ts](../../packages/plugin-sdk/fixtures/selection-v2.ts) | `license`、`latestVersion`、`platforms` | `result.table` |
| 按许可证分组 | [licenses-v2.json](../../tests/fixtures/plugins/licenses-v2.json) | [licenses-v2.ts](../../packages/plugin-sdk/fixtures/licenses-v2.ts) | `license` | `result.text` |

用 v2 模板分别创建空项目，把清单复制到 `plugin.json`，入口复制到 `src/index.ts`，删除模板自带的回显测试。两份样例使用 `@yezi/plugin-sdk/v2`。在独立目录使用 `bun run build` 打包。使用 [mockSelection](../../packages/plugin-sdk/src/testing-v2.ts) 在内存中构造选中项。

- 每项都有名称 `name` 和本轮临时引用 `ref`。未声明的属性缺席。已声明但没有可信资料的值为 `null`。空平台不能解释为不支持。不能把引用用作仓库标识或保存到偏好。
- 只消费交给命令的快照。宿主从本机可信精选清单的原始值取得名称、许可证和明确列出的平台。版本要求有效发布仓具有新鲜且无冲突的公开证据。没有版本时不要用安装版本代替。
- 表格返回 `columns` 和 `rows`。列键与标题分别唯一，单元格键逐个匹配列。每项返回一个所选引用。宿主恢复顺序、显示应用名，提供打开本地详情与复制的入口。详情只读本机资料。用户返回时重新核对该结果，失效时回到选择步骤。
- 本地搜索与分页只服务于原生选择器。共享 Bun 以当前用户权限运行，数据交付范围不限制插件自行读文件或联网。只运行审阅过的代码。

作者可以在测试中调用 [validateResult 和 validateOptions](../../packages/plugin-sdk/tools/results.ts)，以独立模板的 `sdk/limits.json` 核对宿主限额。设备实际执行以 Rust 复核为准。

## v1 在空目录创建回显插件

准备 Bun 1.5.0，在叶子仓库根执行以下命令。目标目录可不存在或为空。脚手架复制 SDK 源码、工具、锁文件及当前包大小限制。生成项目可单独移动，开发不需要编译叶子或发布 npm 包。

```sh
bun packages/plugin-sdk/create.ts ../local-echo
cd ../local-echo
bun install --frozen-lockfile --ignore-scripts
bun run dev
bun run typecheck
bun test
bun run build
```

首次安装开发工具需要联网或已有 Bun 缓存。客户端使用独立的受管 Bun，安装插件时不会运行作者的安装脚本。

1. 在开发版叶子的插件管理中选取 `dist/dev`，确认来源并启用开发实例。开发实例与同名安装包的设置、私有数据、授权相互独立。
2. 主动读取输出格式，再打开有可信公开元数据的 README，在正文操作区选择回显并确认仅本次授权。
3. 编辑 `src/index.ts`，重新运行 `bun run dev`，成功后在客户端重新加载。输出目录内只能有构建工具生成的四个文件。若构建失败，修正后再重试。
4. 修改 `plugin.json` 的身份、发布者、用途和版本，检查 README 和许可。构建命令在 `dist` 生成 `<id>-<version>.zip`，发布时只分发这一个跨平台包。

## v1 清单与命令

参考[最小清单](../../tests/fixtures/plugins/valid.json)、[模板清单](../../packages/plugin-sdk/template/plugin.json)和[模板入口](../../packages/plugin-sdk/template/src/index.ts)。入口使用默认导出。

```ts
import { definePlugin, PluginError } from "@yezi/plugin-sdk"

export default definePlugin({
  commands: {
    async echo({ text, signal }) {
      if (signal.aborted) throw new PluginError("cancelled")
      return { type: "text", content: text }
    },
  },
})
```

- 插件 ID 包含至少两个点分段，如 `example.echo`。段名、局部命令 ID 和设置键以小写字母起头，后续可用小写字母、数字、下划线和连字符。每段最多 64 字节，插件 ID 最多 128 字节。`constructor`、`prototype` 和官方前缀 `yezi.` 保留。v2 还保留 `dev.yezi.`，v1 本地包不能使用官方索引中的 ID。
- `commands` 中的函数名必须与清单中的局部命令 ID 集合一致。位置 `app.readme.actions` 对应权限 `readme`，`app.changelog.actions` 对应 `changelog`。标题使用 `title` 和可选的 `title_en`。
- `permissions.network` 列出外部服务 HTTPS 地址。如会发送数据，填写 `purpose`，并用 `forwarding`、`paid` 如实标明转发和可能收费。网络声明供用户审阅。插件能以当前用户身份读写文件和联网，Worker 无法提供系统权限或同进程数据隔离。只构建和信任经过审查的代码。
- `settings` 的 `kind` 可选 `text`、`enum` 和 `dynamic`。固定枚举的 `default` 必须在 `options` 中。每个动态枚举对应一个同名的 `options` 函数，主动读取时直接返回字符串数组或其 Promise。

## v1 上下文、错误与取消

命令收到 `text` 与 `source`（仓库 `repo`、正文类型 `kind`、文种 `language`）。选项调用没有这两个字段。两者都有界面语言 `locale`、字符串设置 `settings`、`AbortSignal` 类型的 `signal`、同步私有存储 `storage` 与 `diagnostic`。使用 [mockCommand 和 mockOptions](../../packages/plugin-sdk/src/testing.ts) 在测试中直接调用回调。

长任务在分段之间调用 `signal.throwIfAborted()`，将同一信号传给 `fetch`。取消后立即停止工作，已经发出的正文无法收回。抛出 `PluginError` 时只给出[稳定类别](../../packages/plugin-sdk/src/index.ts)，不附加响应体或凭据。宿主统一处理失败，插件不得依赖异常字符串透传。诊断仅传预定义类别。结果返回 `{ type: "text" | "markdown", content: string }`，客户端可按纯文本展示。不要依赖 HTML、外链图片或脚本。

`storage.get(key)` 读取 JSON 值，缺失时为 `undefined`。`set(key, value)` 和 `delete(key)` 修改本次调用的副本。只保存小型偏好，不得写入正文、结果、凭据或密钥。单值及总量见 [plugins 配置](../../config/yezi.toml)。数据不参与应用备份。

## 发布与兼容

构建工具将 SDK 和可内联的纯脚本依赖打包为单个 ESM 文件。新增依赖时锁定精确版本，更新并提交项目的 `bun.lock`。API v1 允许运行时使用宿主已有的 Web 全局对象，允许导入的内建模块列表为空。工具检查残余导入、动态加载、原生模块与额外构建产物，并在作者机器的单独 Bun 进程中加载构建结果以核对导出。模块顶层代码会执行，静态检查无法证明代码安全或识别所有运行时生成的代码。客户端预览只读取静态包信息，安装时解析 JavaScript 语法检查运行时导入。字符串和注释中的导入示例不影响安装。

ZIP 文件顺序固定为 `plugin.json`、`index.js`、`README.md`、`LICENSE`，时间固定为 1980 年 1 月 1 日。同一输入及工具链可重复生成相同摘要。更改包内容须提升 SemVer 版本，并保持同一来源、插件 ID 和发布者。升级前再次核对权限与设置。

清单的 `api` 为 SDK 主版本，独立于包的 `version` 和内部通信版本。同一主版本只新增可选字段。废弃项应在类型声明与指南中标注替代方式并保留到下一主版本。v1 尚无废弃项，`requires` 只支持省略或空数组。只支持 v1 的旧客户端会拒绝 v2。升级到 v2 时更新清单、命令输入、选项和检查函数并提升包版本。旧授权不会迁移。

SDK 本身的测试和双包故障样例复现步骤见 [SDK README](../../packages/plugin-sdk/README.md)。

## 随附包开发与发行校验

[基础翻译](../../plugins/translate/)和[要点提炼](../../plugins/digest/)都使用公开 v2 回调。两款插件互不依赖。各自只把[共用网关实现](../../plugins/shared/)内联进自己的入口。它们按 [Magpie 集成说明](https://github.com/yetone/magpie/blob/main/docs/integrating.md) 读取本机端口，使用 [Bun TCP](https://bun.com/docs/runtime/networking/tcp) 在同一条连接上核对服务与模型，最多提交一次推理。插件私有偏好只记住核验过的端口号，便于检测服务配置变化并要求重新选择和授权。翻译用 [Lezer Markdown](https://github.com/lezer-parser/markdown) 保护文档结构。正文上限为 UTF-8 的 48 KiB，超限时不自动截断或分块。模型回答仍需对照原文核实。

使用 Bun 1.5.0。在仓库根目录执行以下命令，依赖准备完成后，测试使用临时目录和 IPv4 回环模拟服务。

```sh
bun install --cwd packages/plugin-sdk --frozen-lockfile --ignore-scripts
bun install --cwd plugins/translate --frozen-lockfile --ignore-scripts
bun --no-install --no-env-file packages/plugin-sdk/node_modules/typescript/bin/tsc --noEmit -p plugins/tsconfig.json
bun --no-install --no-env-file test ./plugins
bun --no-install --no-env-file plugins/build.ts translate
bun --no-install --no-env-file plugins/build.ts digest
bun --no-install --no-env-file plugins/release.ts check
```

单独构建的 ZIP 在各自的 `dist/` 目录。发行使用版本库内的 [assets/plugins](../../assets/plugins/)，常规客户端构建无需安装插件的构建依赖。变更代码或清单时提高该包版本，复核许可和外发范围，将仍可信的旧包 SHA-256 放入 [listings.json](../../plugins/listings.json) 对应的 `history`。运行 `bun plugins/release.ts write` 同步 ZIP、索引和编译锁。审阅后用 `check` 验证每个字节。缺失、改动或夹带额外文件都会阻止发行。

Windows x64 可用 PowerShell 7.3+ 和 7-Zip 复核两份 NSIS 产物。准备已核验的 Bun 可执行文件与含 `a.zip`、`b.zip` 的 v1 夹具目录。下列脚本只解包，不执行安装器，不使用真实网关。解出的资源先与版本库逐个比对，再由相同版本的 Tauri 测试桥、GPUI 测试窗口与 Core 从隔离数据目录加载。

```powershell
pwsh -NoProfile -File scripts/test-windows-text-plugins.ps1 -BunExe $bun -V1Packages $legacy -TauriInstaller $stable -GpuiInstaller $preview
```

## 执行权限实验

安装本地插件前应将其作为当前用户权限的代码检查。Worker、包签名、权限声明与静态校验都不能阻止插件自行读写文件或联网。收到的公开应用选择是单次快照。SDK 没有原始事件订阅、个人清单或业务写操作。详情见[信任决策](../adr/0042-plugin-trust.md)。

在 Windows x64 可用下列命令复验[共享进程、独立容器与无导入模块](../../crates/yezi-plugins/tests/execution_modes.rs)的区别。传入固定版本的受管 Bun。脚本只对隔离样本运行，会创建并删除随机命名的临时 AppContainer 配置，测试子进程使用临时工作目录和本机模拟服务。这两种实验模式不是插件可用的执行目标。

```powershell
pwsh -NoProfile -File scripts/test-windows-plugin-modes.ps1 -BunExe $bun
```
