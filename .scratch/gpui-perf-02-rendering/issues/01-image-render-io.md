# Issue 01 · 移出渲染阶段的资源文件检查

Status: resolved
Priority: P1
Blocked by: —
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

图标、头像和正文插图可在一次绘制内多次调用 `is_file()`。让渲染只读取内存中的状态，由加载与失效路径处理文件探测。

## Scope

主要涉及 `stores/icon_store.rs`、`components/app_icon.rs`、`components/markdown_view.rs` 及 `modals/share_badge.rs`。覆盖路径命中、显式覆盖、本地参数和远端资源经门面返回的本地路径。

## Implementation Details

1. 把路径格式检查与文件存在性分开。渲染只做纯内存判断，包括本地路径限制、过期时间、单飞标记及失败退避。检查 `peek_cached`、`should_request_cached` 及 `ImageSource` 闭包等间接入口。
2. 加载时在后台校验本地文件，去重同一资源的在途工作。首帧可用占位，完成后通过 GPUI-PERF-01 的定向通知仅唤醒相关消费者。后台结果带当前键和世代，过时结果不得覆盖强制轮换或已登出的状态。
3. 文件被清理或解码失败时，通过可验证的失败反馈或有界后台复核剔除失效路径，保留单次重试和失败退避。缺图使用首字母或透明占位。保持图标容量、资产 LRU 和动态徽章 TTL 语义。

## Acceptance Criteria

- [x] S3 预热后反复绘制图标、头像、普通 Markdown 图片、居中 HTML 图片及徽章，YeZi 的渲染调用链同步文件探测计数为 0。
- [x] 同键并发只发起一次加载。删除已缓存文件后可恢复或进入稳定占位，解码失败不产生循环请求。动态资源到期后可重新获取。
- [x] 直接传入 HTTP、HTTPS 或 data 形式的图片地址不进入 GPUI 图片加载器。旧世代、过期与失败回包不污染当前图片。

## Verification

用临时目录、可控时钟及可计数的文件检查函数验证命中、删除、损坏、TTL 和重试。运行 `cargo test -p yezi-gpui icon_store`、`cargo test -p yezi-gpui app_icon`、`cargo test -p yezi-gpui markdown_view`。

## Comments

本地路径去重、删除复核、解码失败、徽章 TTL 及世代测试通过。图标和头像预热后重绘 10 次未增加后台读取。见[本轮实测和验证边界](../results.md)。
