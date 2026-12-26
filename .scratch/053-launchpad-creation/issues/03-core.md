# 03　实现共享投稿与清单读取

Status: needs-triage

[第一阶段](../spec.md) · Rust 核心 · 依赖 01

## 交付

沿 `crates/yezi-model/src/launchpad_models.rs`、`crates/yezi-catalog/src/launchpad/`、`crates/yezi-core/src/services/launchpad.rs` 和 facade 追踪清单、投稿与预览。统一规范化、字段校验和标签筛选规则。选中筛选时只收录明确标记的项目，保留已有分类和排序。

在 `submission.rs` 的 Issue URL 构建逻辑处理字段编码、旧参数替换及长度。对长手记先验证真实预填能力。无法完整预填时返回可识别状态和分字段可复制的文本，保留基础表单，不静默截断或丢失。

## 验收

- 同一组样例覆盖严格发布校验及客户端容错。错误的可选对象不拖垮整份清单，未知项不生成标签。验证首次拉取、快照回读、旧快照与过期降级。
- 测试中文、换行、加号、井号、百分号及超长输入，构建的 URL 不重复参数。无创作信息的旧预填契约保持有效。
- 共享逻辑经 `yezi-core` 暴露给两端，快照仍只写广场缓存。不引入逐项目额外请求。

## Comments
