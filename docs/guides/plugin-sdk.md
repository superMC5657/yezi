# 用 TypeScript 编写本地插件

## 在空目录创建回显插件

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

## 清单与命令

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

- 插件 ID 包含至少两个点分段，如 `example.echo`。段名、局部命令 ID 和设置键以小写字母起头，后续可用小写字母、数字、下划线和连字符。每段最多 64 字节，插件 ID 最多 128 字节。`constructor`、`prototype` 和官方前缀 `yezi.` 保留。
- `commands` 中的函数名必须与清单中的局部命令 ID 集合一致。位置 `app.readme.actions` 对应权限 `readme`，`app.changelog.actions` 对应 `changelog`。标题使用 `title` 和可选的 `title_en`。
- `permissions.network` 列出外部服务 HTTPS 地址。如会发送数据，填写 `purpose`，并用 `forwarding`、`paid` 如实标明转发和可能收费。网络声明供用户审阅。插件能以当前用户身份读写文件和联网，Worker 无法提供系统权限或同进程数据隔离。只构建和信任经过审查的代码。
- `settings` 的 `kind` 可选 `text`、`enum` 和 `dynamic`。固定枚举的 `default` 必须在 `options` 中。每个动态枚举对应一个同名的 `options` 函数，主动读取时直接返回字符串数组或其 Promise。

## 上下文、错误与取消

命令收到 `text` 与 `source`（仓库 `repo`、正文类型 `kind`、文种 `language`）。选项调用没有这两个字段。两者都有界面语言 `locale`、字符串设置 `settings`、`AbortSignal` 类型的 `signal`、同步私有存储 `storage` 与 `diagnostic`。使用 [mockCommand 和 mockOptions](../../packages/plugin-sdk/src/testing.ts) 在测试中直接调用回调。

长任务在分段之间调用 `signal.throwIfAborted()`，将同一信号传给 `fetch`。取消后立即停止工作，已经发出的正文无法收回。抛出 `PluginError` 时只给出[稳定类别](../../packages/plugin-sdk/src/index.ts)，不附加响应体或凭据。宿主统一处理失败，插件不得依赖异常字符串透传。诊断仅传预定义类别。结果返回 `{ type: "text" | "markdown", content: string }`，客户端可按纯文本展示。不要依赖 HTML、外链图片或脚本。

`storage.get(key)` 读取 JSON 值，缺失时为 `undefined`。`set(key, value)` 和 `delete(key)` 修改本次调用的副本。只保存小型偏好，不得写入正文、结果、凭据或密钥。单值及总量见 [plugins 配置](../../config/yezi.toml)。数据不参与应用备份。

## 发布与兼容

构建工具将 SDK 和可内联的纯脚本依赖打包为单个 ESM 文件。新增依赖时锁定精确版本，更新并提交项目的 `bun.lock`。API v1 允许运行时使用宿主已有的 Web 全局对象，允许导入的内建模块列表为空。工具检查残余导入、动态加载、原生模块与额外构建产物，并在作者机器的单独 Bun 进程中加载构建结果以核对导出。模块顶层代码会执行，静态检查无法证明代码安全或识别所有运行时生成的代码。客户端预览只读取静态包信息，安装时解析 JavaScript 语法检查运行时导入。字符串和注释中的导入示例不影响安装。

ZIP 文件顺序固定为 `plugin.json`、`index.js`、`README.md`、`LICENSE`，时间固定为 1980 年 1 月 1 日。同一输入及工具链可重复生成相同摘要。更改包内容须提升 SemVer 版本，并保持同一来源、插件 ID 和发布者。升级前再次核对权限与设置。

清单的 `api` 为 SDK 主版本，独立于包的 `version` 和内部通信版本。同一主版本只新增可选字段。废弃项应在类型声明与指南中标注替代方式并保留到下一主版本。v1 尚无废弃项，`requires` 只支持省略或空数组。新主版本或未知必需能力会在预检阶段被拒绝。

SDK 本身的测试和双包故障样例复现步骤见 [SDK README](../../packages/plugin-sdk/README.md)。
