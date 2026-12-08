# 通知与操作反馈规范

界面中所有「操作后的结果通知、状态提示与异常反馈」只允许使用以下五种形态。选型只看一个核心问题：**用户的视线当前停留在哪里，以及这个状态是否需要持续存在或人工决策？**

| 形态 | 适用场景 | 组件 / 入口 | 字体与色彩规则 |
| :--- | :--- | :--- | :--- |
| **A. 全局 Toast** | 跨视图/后台推送、弹窗关闭后汇报、跳离应用回流（OAuth）、安装/更新/卸载终态 | `ToastStore` / `ToastLayer`（[feedback.rs](../crates/yezi-gpui/src/components/feedback.rs)） | 正文固定 `text_primary`，左侧 20px 语义图标徽章着色 |
| **B. 行内反馈** | 留在当前设置行、表单或弹窗页脚的原地操作结果 | `InlineNotice` + `FeedbackState`（[feedback.rs](../crates/yezi-gpui/src/components/feedback.rs)） | 图标与文字使用对应语义色（`info` 正文用 `text_secondary` 配 `brand_primary` 图标） |
| **C. 状态横幅** | 页面或卡片内的持续性降级/告警，或需附带修复按钮（重试/刷新/重授权） | `StatusBanner`（[feedback.rs](../crates/yezi-gpui/src/components/feedback.rs)） | 语义底色 + 细描边 + 语义文字，右侧可挂操作按钮 |
| **D. 控件自身态** | 结果直接体现在触发控件自身（已复制、二次确认、进度条、收藏/关注高亮） | 按钮态、`InlineConfirmButton`、进度条 | 不额外追加文字反馈或 Toast |
| **E. 阻塞门禁弹窗** | 外部 `yezi://` 安装授权、缺少 SHA-256 校验清单的安全确认 | `InstallConfirmDialog`（[install_confirm.rs](../crates/yezi-gpui/src/modals/install_confirm.rs)） | 仅用于安全边界决策，禁止用于普通报错 |

## 统一语义等级与生命周期

全站只允许四档 `NoticeTone`（定义于 [palette.rs](../crates/yezi-gpui/src/theme/palette.rs)），颜色 100% 取自 `YeziTheme::global(cx).palette`：

| `NoticeTone` | 适用语义 | 图标与主色 | 底色 Token | 自动消失时长 |
| :--- | :--- | :--- | :--- | :--- |
| `success` | 操作完成、校验通过、已是最新 | `status_success` | `status_success_bg` | Toast 3800 ms；行内默认 4000 ms |
| `info` | 中性状态提示、取消操作、登录引导 | `brand_primary`（文本 `text_secondary`） | `brand_subtle` | Toast 3800 ms；行内默认 4000 ms |
| `warning` | 部分成功、高延迟、权限缺失、离线缓存、破坏性操作前置提示 | `status_warning` | `status_warning_bg` | Toast 4500 ms；行内 / 横幅**持久保留** |
| `error` | 请求失败、校验阻断、篡改拦截 | `status_danger` | `status_danger_bg` | Toast 5000 ms；行内 / 横幅**持久保留** |

### 生命周期原则

- **`success` / `info`**：瞬时完成确认，到期自动清除，不长期占用版面。
- **`warning` / `error`**：在行内反馈与横幅中**持久保留**（不自动消失），直到用户再次触发操作、修改相关输入或条件恢复，避免用户尚未看清报错原因便消失。

## 选型边界与禁止项

1. **禁止原地微操作成功弹 Toast**：切换设置项（主题/语言/字号/缩放）、收藏切换、启动应用、打开详情、复制路径等原地可见结果的操作，成功时**静默生效或仅更新控件态**，只在失败时反馈。
2. **禁止双通道重复通知**：同一操作不得既在弹窗/行内出 `InlineNotice` 又弹全局 Toast。在弹窗（如 `RulesManagerModal`）内触发的规则变更仅在弹窗页脚呈现，不在右下角重复弹出 Toast。
3. **离开页面兜底原则**：客户端自更新等长耗时操作，用户停留在当前视图时只更新行内状态；仅当用户已切离设置视图或行组件已销毁时，才改由 Toast 通知结果。
4. **禁止硬编码状态色值**：通知、校验、横幅禁止出现硬编码 hex（如 `#10b981`、`#ef4444`、`#ea580c`、`#f87171`、`#eab308`、`#f59e0b`），一律取自 `YeziTheme::global(cx).palette` 的 `status_*` / `brand_*` / `text_*` 字段（经 `NoticeTone` 映射）。
5. **文案与颜色语义一致**：如镜像测速成功但延迟 `>= 400 ms` 归为 `warning`（提示高延迟），仅请求失败或超时才归为 `error`（禁止「连接正常」标红）。

## 检查

[feedback.rs](../crates/yezi-gpui/src/components/feedback.rs) 与 [theme/tests.rs](../crates/yezi-gpui/src/theme/tests.rs) 中的 `static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table` 验证共享反馈原语行为并扫描全部源码，防止硬编码状态色值回流。
