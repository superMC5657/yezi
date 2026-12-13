use std::collections::VecDeque;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Intervals(VecDeque<Duration>);

#[derive(PartialEq, Debug)]
pub(crate) struct Summary {
    pub samples: usize,
    pub p50: Duration,
    pub p95: Duration,
    pub over_budget: f64,
}

impl Intervals {
    pub fn record(&mut self, interval: Duration) {
        if self.0.len() == 4096 {
            self.0.pop_front();
        }
        self.0.push_back(interval);
    }

    pub fn summary(&self) -> Option<Summary> {
        let len = self.0.len();
        if len == 0 {
            return None;
        }
        let mut sorted = Vec::from(self.0.clone());
        sorted.sort_unstable();
        let over = len - sorted.partition_point(|&d| d <= Duration::from_micros(16_700));
        Some(Summary {
            samples: len,
            p50: sorted[len.div_ceil(2) - 1],
            p95: sorted[(95 * len).div_ceil(100) - 1],
            over_budget: over as f64 / len as f64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_frames_have_no_percentiles() {
        let samples = Intervals::default();
        assert_eq!(samples.summary(), None);
    }

    #[test]
    fn one_long_frame_is_over_budget() {
        let mut samples = Intervals::default();
        let long = Duration::from_millis(120);
        samples.record(long);
        assert_eq!(
            samples.summary(),
            Some(Summary {
                samples: 1,
                p50: long,
                p95: long,
                over_budget: 1.0
            })
        );
    }

    #[test]
    fn nearest_rank_and_budget_ratio_use_all_intervals() {
        let mut samples = Intervals::default();
        for ms in (1..=20).rev() {
            samples.record(Duration::from_millis(ms));
        }
        let summary = samples.summary().unwrap();
        assert_eq!(summary.samples, 20);
        assert_eq!(summary.p50, Duration::from_millis(10));
        assert_eq!(summary.p95, Duration::from_millis(19));
        assert_eq!(summary.over_budget, 0.2);
    }

    #[test]
    fn keeps_only_the_last_4096_intervals() {
        let mut samples = Intervals::default();
        samples.record(Duration::from_secs(1));
        for _ in 0..4096 {
            samples.record(Duration::from_micros(16_700));
        }
        let summary = samples.summary().unwrap();
        assert_eq!(summary.samples, 4096);
        assert_eq!(summary.over_budget, 0.0);
    }
}
