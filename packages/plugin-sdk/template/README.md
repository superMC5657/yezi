# 本地回显

在叶子 README 页面展示正文，可主动读取输出格式。仅在本地处理。私有存储只记录最后使用的格式。

使用 Bun 1.5.0。首次执行 `bun install --frozen-lockfile --ignore-scripts`。执行 `bun run dev` 后在开发版叶子中选取 `dist/dev`。编辑后再次构建并在叶子中重新加载。

发布前更新清单、许可和本说明。运行 `bun run typecheck`、`bun test`、`bun run build`，分发 `dist` 内的 ZIP。
