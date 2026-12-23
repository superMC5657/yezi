//! 实例内的 GitHub 请求统计。标签只允许固定场景，不接收 URL、查询、仓库名或凭据。
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

const WINDOW: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scene {
    Search,
    Starred,
    Repo,
    Platforms,
    ListFirst,
    ListNext,
    ListSkip,
    Detail,
    Updates,
    Trends,
    NewBoard,
    OtherRest,
    OtherGraphql,
}

#[derive(Clone, Copy)]
pub enum Sample {
    Local,
    Stale,
    Probe,
    Http(Option<u16>, Duration),
    Graphql { bytes: usize, cost: Option<u64> },
    Jump { cold: bool },
    ListRows { total: usize, missing: usize },
}

#[derive(Clone, Default)]
struct Series {
    local: u64,
    stale: u64,
    probes: u64,
    ok: u64,
    not_modified: u64,
    other: u64,
    latencies: VecDeque<u64>,
    events: u64,
    bytes: usize,
    points: u64,
    cost_samples: u64,
    jumps: u64,
    cold: u64,
    rows: usize,
    missing: usize,
}

impl Series {
    fn record(&mut self, sample: Sample) {
        self.events += 1;
        match sample {
            Sample::Graphql { bytes, cost } => {
                self.bytes += bytes;
                if let Some(cost) = cost {
                    self.points += cost;
                    self.cost_samples += 1;
                }
            }
            Sample::Jump { cold } => {
                self.jumps += 1;
                self.cold += u64::from(cold);
            }
            Sample::ListRows { total, missing } => {
                self.rows += total;
                self.missing += missing;
            }
            Sample::Local => self.local += 1,
            Sample::Stale => self.stale += 1,
            Sample::Probe => self.probes += 1,
            Sample::Http(status, elapsed) => {
                match status {
                    Some(200) => self.ok += 1,
                    Some(304) => self.not_modified += 1,
                    _ => self.other += 1,
                }
                if self.latencies.len() == WINDOW {
                    self.latencies.pop_front();
                }
                self.latencies.push_back(elapsed.as_millis() as u64);
            }
        }
    }

    fn count(&self) -> u64 {
        self.events
    }

    fn report(&self, scene: Scene) {
        log::debug!(target: "github_metrics",
            "scene={scene:?} local={} http_200={} http_304={} other={} stale={} probes={} samples={} p95_ms={} gql_body_bytes={} gql_points={} cost_samples={} jumps={} cold_jumps={} rows={} missing={}",
            self.local, self.ok, self.not_modified, self.other, self.stale,
            self.probes, self.latencies.len(), self.p95_ms().unwrap_or(0),
            self.bytes, self.points, self.cost_samples, self.jumps, self.cold,
            self.rows, self.missing);
    }

    fn p95_ms(&self) -> Option<u64> {
        let mut values: Vec<_> = self.latencies.iter().copied().collect();
        let rank = (values.len() * 95).div_ceil(100).checked_sub(1)?;
        Some(*values.select_nth_unstable(rank).1)
    }
}

#[derive(Default)]
pub(crate) struct RequestMetrics(Mutex<HashMap<Scene, Series>>);
impl Drop for RequestMetrics {
    fn drop(&mut self) {
        let metrics = self.0.get_mut().unwrap_or_else(|e| e.into_inner());
        for (scene, series) in metrics {
            if !series.count().is_multiple_of(32) {
                series.report(*scene);
            }
        }
    }
}

tokio::task_local! { static SCENE: Scene; }
tokio::task_local! { static LIST_PHASE: Scene; }

impl Scene {
    pub async fn track<F: std::future::Future>(self, future: F) -> F::Output {
        SCENE.scope(self, future).await
    }

    // 列表分阶段的耗时另行统计，保留搜索、Star 与新仓榜各自的请求总量。
    pub(super) async fn list_phase<F: std::future::Future>(self, future: F) -> F::Output {
        LIST_PHASE.scope(self, future).await
    }

    pub fn record(self, sample: Sample) {
        let Some(ctx) = crate::CatalogContext::scoped() else {
            return;
        };
        let mut metrics = ctx.metrics.0.lock().unwrap_or_else(|e| e.into_inner());
        let series = metrics.entry(self).or_default();
        series.record(sample);
        // 批量回填可能一次命中几十个本地条目。定期汇总，锁外计算分位数和写日志。
        if log::log_enabled!(log::Level::Debug) && series.count().is_multiple_of(32) {
            let snapshot = series.clone();
            drop(metrics);
            snapshot.report(self);
        }
    }
}

fn record_request(default: Scene, sample: Sample) {
    let scene = SCENE.try_with(|scene| *scene).unwrap_or(default);
    scene.record(sample);
    if matches!(scene, Scene::Search | Scene::Starred) {
        if let Ok(phase) = LIST_PHASE.try_with(|phase| *phase) {
            phase.record(sample);
        }
    }
}

pub(super) fn graphql(bytes: usize, cost: Option<u64>) {
    record_request(Scene::OtherGraphql, Sample::Graphql { bytes, cost });
}

pub(super) fn http(default: Scene, status: Option<u16>, elapsed: Duration) {
    record_request(default, Sample::Http(status, elapsed));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn board_traffic_does_not_count_as_search_first_page() {
        let ctx = std::sync::Arc::new(crate::CatalogContext::default());
        ctx.scope(Scene::NewBoard.track(Scene::ListFirst.list_phase(async {
            graphql(23, Some(1));
        })))
        .await;
        let metrics = ctx.metrics.0.lock().unwrap();
        assert_eq!(metrics[&Scene::NewBoard].bytes, 23);
        assert!(!metrics.contains_key(&Scene::ListFirst));
    }

    #[tokio::test]
    async fn conditional_get_reports_actual_statuses_without_resource_identifiers() {
        use crate::github::http::{get_with_etag, EtagGetOutcome};
        use crate::test_support::{serve_concurrent, Reply};
        let srv = serve_concurrent(|request| async move {
            if request.to_ascii_lowercase().contains("if-none-match") {
                Reply::status("304 Not Modified")
            } else {
                Reply::ok("[]").header("ETag", "fixture")
            }
        })
        .await;
        let ctx = std::sync::Arc::new(crate::CatalogContext::default());
        let client = crate::shared_http_client();
        let headers = reqwest::header::HeaderMap::new();
        for etag in [None, Some("fixture")] {
            let response = ctx
                .scope(Scene::Starred.track(get_with_etag(
                    &client,
                    "https://api.github.com/users/fixture/starred",
                    Some(&srv.base),
                    &headers,
                    etag,
                )))
                .await;
            assert_eq!(
                matches!(response, EtagGetOutcome::NotModified),
                etag.is_some()
            );
        }
        let metrics = ctx.metrics.0.lock().unwrap();
        assert_eq!(metrics.len(), 1);
        let row = &metrics[&Scene::Starred];
        assert_eq!((row.ok, row.not_modified, row.count()), (1, 1, 2));
    }

    #[tokio::test]
    async fn metrics_keep_a_bounded_latency_window_per_scene_and_instance() {
        let ctx = std::sync::Arc::new(crate::CatalogContext::default());
        ctx.scope(Scene::Platforms.track(async {
            for ms in 0..=WINDOW {
                http(
                    Scene::OtherRest,
                    Some(200),
                    Duration::from_millis(ms as u64),
                );
            }
            Scene::Platforms.record(Sample::Probe);
            Scene::Search.record(Sample::Local);
            Scene::Search.record(Sample::Stale);
            Scene::Search
                .track(async {
                    http(Scene::OtherRest, Some(304), Duration::from_millis(8));
                })
                .await;
        }))
        .await;
        let metrics = ctx.metrics.0.lock().unwrap();
        let p = &metrics[&Scene::Platforms];
        assert_eq!(
            (p.probes, p.ok, p.latencies.len(), p.p95_ms()),
            (1, 129, 128, Some(122))
        );
        let s = &metrics[&Scene::Search];
        assert_eq!(
            (s.local, s.stale, s.not_modified, s.p95_ms()),
            (1, 1, 1, Some(8))
        );
        assert!(crate::CatalogContext::default()
            .metrics
            .0
            .lock()
            .unwrap()
            .is_empty());
    }
}
