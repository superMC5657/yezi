# 05　TypeScript SDK、开发模板与打包工具

Status: resolved

[055 规格](../spec.md) · 前置 02

## 交付

建立 `packages/plugin-sdk`。提供 `definePlugin`、命令和选项上下文、取消信号、结构化错误、插件存储及脱敏诊断接口。作者无需接触 IPC 或模型网关。交付可本地运行的模板，文档放 `docs/guides/` 并登记索引。新项目可依次运行 `bun run dev`、`bun run typecheck`、`bun test` 和 `bun run build`，无需先公开发布 SDK 或脚手架。

源码为 `src/index.ts`，构建生成自包含的 `index.js`。锁定工具和依赖，内联 SDK 及可打包的纯脚本依赖。列明允许的运行时内建模块。检查残余外部依赖、动态远端导入、原生扩展与额外文件，固定 ZIP 文件顺序和元数据。说明静态检查的局限。

## 验收

- 在空目录用模板实现回显命令和动态选项。脚手架提供模拟上下文和错误样例，打包不要求构建叶子。两次相同输入生成相同摘要。
- 断网且安装目录无 node_modules 时可运行。拒绝清单和导出不符、未知必需能力、缺失依赖和原生模块。验证本地开发与归档调用结果一致。
- 用 v1 兼容样例与不支持的下一主版本测试。开发指南包含升级、废弃、取消和错误处理。

## Comments

公开 SDK、开发模板、版本锁和确定性 ZIP 已验证。见[作者指南](../../../docs/guides/plugin-sdk.md)。见[验收记录](../acceptance.md)。
