# 明确 GPUI 搜索续页的返回字段

Status: needs-triage

## 观察

`apps/gpui/src/views/search/search_controller.rs` 的续页分支用四元组传递行、has_more、has_private 和 PageSource。两个相邻的布尔值容易在新增来源时写反，编译器无法发现。这是维护风险，目前没有复现字段错位。

## 后续核对

如再调整分页来源，可改用局部具名结构，并分别覆盖磁盘、网络和回退分支中两个布尔值不同的情况。保持共享核心的缓存策略与 IPC 协议不变。
