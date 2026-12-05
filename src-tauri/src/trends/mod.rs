//! 趋势榜后端聚合模块：抓榜传输、HTML/JSON 解析、429 重试、排序与 L2 排行索引缓存。

pub mod http;
pub mod models;
pub mod parse;
pub mod service;

#[cfg(test)]
mod tests;

pub use service::get_trend_board;
