//! 主线程局部统计。只有启动时显式启用才创建状态，不注册时钟或请求绘制。
//! 名称限源码常量，禁止传入载荷、仓库坐标、路径或用户内容。

mod stats;

use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Instant;

thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

struct Trace {
    start: Instant,
    milestones_ms: BTreeMap<&'static str, f64>,
    counts: BTreeMap<&'static str, u64>,
    last_paint: Option<Instant>,
    intervals: stats::Intervals,
}

impl Trace {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            milestones_ms: BTreeMap::new(),
            counts: BTreeMap::new(),
            last_paint: None,
            intervals: stats::Intervals::default(),
        }
    }

    fn mark(&mut self, key: &'static str, at: Instant) {
        self.milestones_ms
            .entry(key)
            .or_insert_with(|| (at - self.start).as_secs_f64() * 1000.);
    }
}

pub fn init() {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if *ENABLED.get_or_init(|| std::env::var_os("YEZI_FRAME_TRACE").is_some_and(|v| v == "1")) {
        TRACE.with_borrow_mut(|trace| {
            trace.get_or_insert_with(Trace::new);
        });
    }
}

pub fn enabled() -> bool {
    TRACE.with_borrow(Option::is_some)
}

fn record(f: impl FnOnce(&mut Trace)) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            f(trace);
        }
    });
}

pub fn milestone(key: &'static str) {
    record(|t| t.mark(key, Instant::now()));
}

pub fn count(key: &'static str) {
    record(|t| *t.counts.entry(key).or_default() += 1);
}

/// 队列长度是取出本批后尚未处理的事件数。保留总量和高水位，不保留事件载荷。
pub fn batch(len: usize, backlog: usize) {
    record(|t| {
        *t.counts.entry("batch.count").or_default() += 1;
        *t.counts.entry("batch.events").or_default() += len as u64;
        for (key, value) in [("batch.max", len), ("backlog.max", backlog)] {
            let current = t.counts.entry(key).or_default();
            *current = (*current).max(value as u64);
        }
    });
}

/// 主窗口画布进入 GPUI paint 的时间，不代表 GPU 提交或屏幕呈现。
pub fn draw() {
    record(|t| {
        let now = Instant::now();
        if let Some(prev) = t.last_paint.replace(now) {
            t.intervals.record(now - prev);
        } else {
            t.mark("first_paint", now);
        }
        *t.counts.entry("paint").or_default() += 1;
    });
}

pub fn report() -> String {
    TRACE.with_borrow(|trace| {
        let Some(t) = trace else { return String::new() };
        let summary = t.intervals.summary();
        json!({
            "milestones_ms": t.milestones_ms,
            "counts": t.counts,
            "paint_intervals": {
                "samples": summary.as_ref().map_or(0, |s| s.samples),
                "p50_ms": summary.as_ref().map(|s| s.p50.as_secs_f64() * 1000.),
                "p95_ms": summary.as_ref().map(|s| s.p95.as_secs_f64() * 1000.),
                "over_16_7_ms_ratio": summary.map(|s| s.over_budget),
            }
        })
        .to_string()
    })
}

#[cfg(test)]
pub fn enable_for_test() {
    TRACE.set(Some(Trace::new()));
}

#[cfg(test)]
pub fn reset() {
    record(|t| *t = Trace::new());
}

#[cfg(test)]
pub fn value(key: &str) -> u64 {
    TRACE.with_borrow(|trace| {
        trace
            .as_ref()
            .and_then(|t| t.counts.get(key))
            .copied()
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_size_and_backlog_are_distinct() {
        enable_for_test();
        batch(64, 192);
        batch(8, 0);
        assert_eq!(value("batch.count"), 2);
        assert_eq!(value("batch.events"), 72);
        assert_eq!(value("batch.max"), 64);
        assert_eq!(value("backlog.max"), 192);
    }

    #[test]
    fn trace_is_opt_in_and_reset_separates_phases() {
        count("build.row");
        draw();
        assert!(report().is_empty());

        enable_for_test();
        count("build.row");
        draw();
        assert_eq!(value("build.row"), 1);
        assert_eq!(value("paint"), 1);
        let summary: serde_json::Value = serde_json::from_str(&report()).unwrap();
        assert_eq!(summary["paint_intervals"]["samples"], 0);

        reset();
        draw();
        assert_eq!(value("build.row"), 0);
        let summary: serde_json::Value = serde_json::from_str(&report()).unwrap();
        assert_eq!(summary["paint_intervals"]["samples"], 0);
    }
}
