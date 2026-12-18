//! `IconFetch` 四路世代通道：搜索 / 趋势 / Star 列表 / 广场各持独立世代计数器。
//!
//! 流式探测命中按 ADR-0015 双重世代新鲜度检查合入 `app_icon_cycles`（新鲜世代全量收编，
//! 过期世代只补空槽）并同步 `repo_card_cache` 图标；仅当前世代经 [`IconEventSink`] 发射
//! `CoreEvent::IconReady`。

use super::{IconFetchCtx, IconFetchJob, IconReadyPayload, RepoCoord};
use crate::db::Database;
use crate::events::EventHub;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use yezi_net::lifecycle::CancellationToken;

/// A lane's generation and cancellation authority belong to one catalog.
#[derive(Debug, Default)]
pub struct LaneGenerations {
    search: Mutex<(u64, CancellationToken)>,
    trend: Mutex<(u64, CancellationToken)>,
    starred: Mutex<(u64, CancellationToken)>,
    launchpad: Mutex<(u64, CancellationToken)>,
}

impl LaneGenerations {
    pub fn new() -> Self {
        Self::default()
    }
    fn state(&self, lane: IconLane) -> std::sync::MutexGuard<'_, (u64, CancellationToken)> {
        match lane {
            IconLane::Search => &self.search,
            IconLane::Trend => &self.trend,
            IconLane::Starred => &self.starred,
            IconLane::Launchpad => &self.launchpad,
        }
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    }
    pub fn advance(&self, lane: IconLane) -> u64 {
        let mut state = self.state(lane);
        state.1.cancel();
        *state = (state.0.wrapping_add(1), CancellationToken::new());
        state.0
    }
    pub fn current(&self, lane: IconLane) -> u64 {
        self.state(lane).0
    }
    fn token(&self, lane: IconLane, generation: u64) -> Option<CancellationToken> {
        let state = self.state(lane);
        (state.0 == generation).then(|| state.1.child_token())
    }
}

/// 补图世代通道：每路世代独立推进，互不取消。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconLane {
    /// 在线搜索：每次 `search_apps_online` 推进。
    Search,
    /// 趋势榜：每次 `enrich_trend_repos` 推进。
    Trend,
    /// Star 列表：新查询第 1 页推进，续拉页沿用。
    Starred,
    /// 广场：每次 `get_launchpad_feed` 推进。
    Launchpad,
}

impl IconLane {
    /// 补探上下文所属通道与其携带的期望世代。
    pub fn of(ctx: &IconFetchCtx) -> (IconLane, u64) {
        match ctx {
            IconFetchCtx::Search { gen, .. } => (IconLane::Search, *gen),
            IconFetchCtx::Trend { gen, .. } => (IconLane::Trend, *gen),
            IconFetchCtx::Starred { gen } => (IconLane::Starred, *gen),
            IconFetchCtx::Launchpad { gen } => (IconLane::Launchpad, *gen),
        }
    }
}

/// `CoreEvent::IconReady` 事件接收端：生产注入 `EventHub`，测试注入内存收集器。
pub trait IconEventSink: Send + Sync {
    fn icon_ready(&self, payload: &IconReadyPayload);
}

impl IconEventSink for EventHub {
    fn icon_ready(&self, payload: &IconReadyPayload) {
        super::emit_icon_ready(self, payload);
    }
}

/// 合并流式命中图标：新鲜世代全量合并，过期世代仅补对应空槽而不改选中态；返回是否 pinned。
pub(super) fn merge_stream_hit(
    cycle: &mut crate::db::AppIconCycle,
    level: i32,
    url: &str,
    keep_cataloged: bool,
    now: i64,
    fresh: bool,
) -> bool {
    if fresh {
        super::merge_detail_icon(cycle, level, url, keep_cataloged, now)
    } else {
        super::fill_probe_slot(cycle, level, url);
        cycle.pinned
    }
}

/// 仅做 DB 阶段世代校验与合并，返回待缓存并通知的 `(selected_url, level)`。
pub(super) fn request_is_current() -> bool {
    crate::RuntimeSignals::scoped().is_none_or(|s| s.is_auth_generation(s.request_generation()))
}

fn stage_stream_hit_with(
    db: &Mutex<Database>,
    job: &IconFetchJob,
    url: &str,
    level: i32,
    current_gen: &dyn Fn() -> u64,
) -> Option<(String, i32)> {
    let (_, expected_gen) = IconLane::of(&job.ctx);
    let mut emit_target: Option<(String, i32)> = Some((url.to_string(), level));
    if let Ok(db) = db.lock() {
        if !request_is_current() {
            return None;
        }
        // 读旧行合并：保留已有槽位与 pinned 选择，过期命中仅补空槽。
        let mut cycle = db
            .get_icon_cycle(&job.id)
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                let mut c = crate::db::AppIconCycle::new(&job.id, &job.owner, &job.repo);
                c.is_cataloged = false;
                c
            });
        let keep_cataloged = cycle.is_cataloged;
        let old_selected = cycle.selected_url.clone();
        let fresh = current_gen() == expected_gen;
        let was_pinned = merge_stream_hit(
            &mut cycle,
            level,
            url,
            keep_cataloged,
            crate::now_secs(),
            fresh,
        );
        // 未 pinned 且选中变化时清除旧 cache_file，等待按新地址重新缓存。
        if !was_pinned && cycle.selected_url != old_selected {
            cycle.cache_file = String::new();
        }
        let _ = db.with_immediate_transaction(|| {
            db.upsert_icon_cycle(&cycle)?;
            Ok(())
        });
        if fresh {
            let _ = db.sync_repo_card_icon(&job.id, &cycle.selected_url, false);
        }
        emit_target = if was_pinned
            || cycle.selected_url.trim().is_empty()
            || (cycle.selected_url == old_selected && cycle.selected_url.trim() != url.trim())
        {
            None
        } else {
            Some((cycle.selected_url.clone(), cycle.level))
        };
    }
    if current_gen() != expected_gen {
        return None;
    }
    emit_target
}

/// 流式命中落库与发射（世代来源可注入）：落库前与发射前各检查一次世代，
/// 落库与发射之间世代被推进时仍只写库不发射；同步单测用推导本地路径占位。
#[cfg(test)]
pub(crate) fn record_stream_hit_with(
    db: &Mutex<Database>,
    job: &IconFetchJob,
    url: &str,
    level: i32,
    via: &str,
    current_gen: &dyn Fn() -> u64,
    sink: &dyn IconEventSink,
) {
    if let Some((selected_url, selected_level)) =
        stage_stream_hit_with(db, job, url, level, current_gen)
    {
        let ext = super::infer_ext_from_url(&selected_url).unwrap_or("png");
        let fname = super::hash_icon_filename(&selected_url, ext);
        sink.icon_ready(&super::icon_ready_payload(
            job,
            PathBuf::from(fname),
            selected_url,
            selected_level,
            via,
        ));
    }
}

/// 解析或下载选中图标到本地磁盘目录并回写 `cache_file`，返回本地绝对路径。
async fn resolve_local_icon_path(
    context: &crate::CatalogContext,
    db: &Arc<Mutex<Database>>,
    icons_dir: &Path,
    job_id: &str,
    selected_url: &str,
    selected_level: i32,
) -> Option<PathBuf> {
    let dir = super::cache::ensure_icons_dir(icons_dir);
    let url_owned = selected_url.to_string();
    let dir_clone = dir.clone();
    if let Ok(Some((path, fname))) =
        tokio::task::spawn_blocking(move || super::find_cached_icon_by_url(&dir_clone, &url_owned))
            .await
    {
        if let Ok(guard) = db.lock() {
            let _ = guard.set_icon_cycle_selected(job_id, selected_level, selected_url, &fname);
        }
        return Some(path);
    }

    let client = super::cache::new_configured_icon_client();
    let cached_fname =
        super::cache::cache_icon_url_shared(context, db, &client, &dir, selected_url, false)
            .await?;
    if let Ok(guard) = db.lock() {
        if !request_is_current() {
            return None;
        }
        let _ = guard.set_icon_cycle_selected(job_id, selected_level, selected_url, &cached_fname);
    }
    Some(dir.join(cached_fname))
}

#[derive(Clone)]
struct LaneSink {
    context: Arc<crate::CatalogContext>,
    db: Arc<Mutex<Database>>,
    events: EventHub,
    icons_dir: PathBuf,
    lanes: Arc<LaneGenerations>,
}

async fn emit_stream_hit(sink: LaneSink, job: IconFetchJob, url: String, level: i32, via: String) {
    let (lane, expected_gen) = IconLane::of(&job.ctx);
    let current = || sink.lanes.current(lane);
    let Some((selected_url, selected_level)) =
        stage_stream_hit_with(&sink.db, &job, &url, level, &current)
    else {
        return;
    };
    let local_path = resolve_local_icon_path(
        &sink.context,
        &sink.db,
        &sink.icons_dir,
        &job.id,
        &selected_url,
        selected_level,
    )
    .await;
    if current() != expected_gen || !request_is_current() {
        return;
    }
    sink.events.icon_ready(&super::icon_ready_payload(
        &job,
        local_path.unwrap_or_default(),
        selected_url,
        selected_level,
        &via,
    ));
}

fn spawn_for_generation(
    signals: &crate::RuntimeSignals,
    lanes: &LaneGenerations,
    ctx: &IconFetchCtx,
    work: impl std::future::Future<Output = ()> + Send + 'static,
) -> bool {
    let (lane, generation) = IconLane::of(ctx);
    let Some(lease) = lanes.token(lane, generation) else {
        return false;
    };
    let stamp = signals.request_generation();
    let scoped = signals.clone();
    signals.spawn_managed(&tokio::runtime::Handle::current(), async move {
        tokio::select! {
            biased;
            _ = lease.cancelled() => {}
            _ = scoped.scope_request(stamp, work) => {}
        }
    })
}

/// Cancel the real in-flight body when the same lane advances. Other lanes
/// and any surviving #33 subscribers keep their own leases.
pub fn spawn_icon_fetch_lane(
    host: &impl crate::CatalogHost,
    hub: &EventHub,
    ctx: IconFetchCtx,
    coords: Vec<RepoCoord>,
    token: Option<String>,
) {
    spawn_icon_fetch_lane_with(host, hub, ctx, coords, |sink, jobs| {
        let should_stop: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| !request_is_current());
        super::fetch_icons_stream(
            sink,
            jobs,
            token,
            crate::config::get_project_config().limits.icon_fetch,
            emit_stream_hit,
            Some(should_stop),
        )
    });
}

fn spawn_icon_fetch_lane_with<F, W>(
    host: &impl crate::CatalogHost,
    hub: &EventHub,
    ctx: IconFetchCtx,
    coords: Vec<RepoCoord>,
    work: F,
) -> bool
where
    F: FnOnce(LaneSink, Vec<IconFetchJob>) -> W,
    W: std::future::Future<Output = ()> + Send + 'static,
{
    if coords.is_empty() {
        return false;
    }
    let lanes = &host.catalog_ctx().icon_lanes;
    let jobs = coords
        .into_iter()
        .map(|coord| coord.into_job(ctx.clone()))
        .collect();
    let context = host.catalog_ctx().clone();
    let work = work(
        LaneSink {
            context: host.catalog_ctx().clone(),
            db: Arc::clone(host.db_handle()),
            events: hub.clone(),
            icons_dir: host.icons_dir(),
            lanes: Arc::clone(lanes),
        },
        jobs,
    );
    spawn_for_generation(host.signals(), lanes, &ctx, async move {
        context.scope(work).await
    })
}

pub fn spawn_starred_icon_stream(
    host: &impl crate::CatalogHost,
    hub: &EventHub,
    coords: Vec<RepoCoord>,
    token: Option<String>,
    new_query: bool,
) {
    let lanes = &host.catalog_ctx().icon_lanes;
    let gen = if new_query {
        lanes.advance(IconLane::Starred)
    } else {
        lanes.current(IconLane::Starred)
    };
    spawn_icon_fetch_lane(host, hub, IconFetchCtx::Starred { gen }, coords, token);
}

pub fn spawn_launchpad_icon_stream(
    host: &impl crate::CatalogHost,
    hub: &EventHub,
    coords: Vec<RepoCoord>,
    token: Option<String>,
) {
    let gen = host.catalog_ctx().icon_lanes.advance(IconLane::Launchpad);
    spawn_icon_fetch_lane(host, hub, IconFetchCtx::Launchpad { gen }, coords, token);
}

#[cfg(test)]
mod generation_tests {
    use super::{IconLane, LaneGenerations};

    #[test]
    fn independent_lane_generations_do_not_interfere() {
        let a = LaneGenerations::new();
        let b = LaneGenerations::new();
        assert_eq!(a.advance(IconLane::Search), 1);
        assert_eq!(a.advance(IconLane::Search), 2);
        assert_eq!(b.current(IconLane::Search), 0);
        assert_eq!(b.advance(IconLane::Search), 1);
        assert_eq!(a.current(IconLane::Trend), 0);
    }
}

#[cfg(test)]
#[tokio::test]
async fn issue34_three_icon_generations_cancel_the_actual_slow_response_body() {
    use crate::CatalogHost as _;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let host = crate::TestCatalogHost::test_with_dir(
        Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
        root.path().to_path_buf(),
    );
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = EventHub::default();
    let url = format!("http://{}/fixture.svg", server.local_addr().unwrap());
    let succeeded = Arc::new(AtomicUsize::new(0));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let body = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'></svg>";
    let (mut prior, mut closed) = (None::<tokio::net::TcpStream>, 0);
    for gen in 1..=3 {
        assert_eq!(host.catalog_ctx().icon_lanes.advance(IconLane::Search), gen);
        assert!(spawn_icon_fetch_lane_with(
            &host,
            &hub,
            IconFetchCtx::Search {
                search_id: "fixture".into(),
                gen
            },
            vec![RepoCoord {
                id: "fixture/app".into(),
                owner: "fixture".into(),
                repo: "app".into()
            }],
            |_, jobs| {
                assert_eq!(jobs.len(), 1);
                let (url, succeeded, client) = (url.clone(), succeeded.clone(), client.clone());
                async move {
                    if let Ok(result) = super::cache::download_icon_bytes(&client, &url).await {
                        assert_eq!(result, body);
                        succeeded.fetch_add(1, SeqCst);
                    }
                }
            },
        ));
        if let Some(mut old) = prior.take() {
            let mut probe = [0u8; 1];
            let result = tokio::time::timeout(Duration::from_secs(1), old.read(&mut probe))
                .await
                .expect("the old HTTP body was not cancelled");
            assert!(
                matches!(result, Ok(0))
                    || result.unwrap_err().kind() == std::io::ErrorKind::ConnectionReset
            );
            closed += 1;
        }
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(2), server.accept())
            .await
            .unwrap()
            .unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            header.push(stream.read_u8().await.unwrap());
        }
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
        // A partial response body proves we aren't merely rejecting before dispatch.
        stream.write_all(&body[..1]).await.unwrap();
        if gen == 3 {
            stream.write_all(&body[1..]).await.unwrap();
            tokio::time::timeout(Duration::from_secs(2), async {
                while succeeded.load(SeqCst) == 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        } else {
            prior = Some(stream);
        }
    }
    assert_eq!(closed, 2);
    assert_eq!(succeeded.load(SeqCst), 1);
    assert_eq!(host.catalog_ctx().icon_lanes.current(IconLane::Trend), 0);
    host.signals().tasks().drain().await;
    assert!(host.signals().tasks().is_empty());
    println!("YEZI34_LANE real_old_connections_closed=2 surviving_generation_completed=1");
}
