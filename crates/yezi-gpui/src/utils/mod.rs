//! 跨视图与弹窗复用的纯领域辅助模块（不依赖 GPUI 实体）。

pub mod app_helper;
pub mod collection_share;
pub mod external;
pub mod launchpad_submit;
pub mod share_badge;
#[cfg(test)]
pub mod source_scan;
pub mod time;
