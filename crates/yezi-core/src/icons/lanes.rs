//! `IconFetch` 四路世代通道：搜索 / 趋势 / Star 列表 / 广场各持独立世代计数器。
//!
//! 流式探测命中按 ADR-0015 双重世代新鲜度检查合入 `app_icon_cycles`（新鲜世代全量收编，
//! 过期世代只补空槽）并同步 `repo_card_cache` 图标；仅当前世代经 [`IconEventSink`] 发射
//! `CoreEvent::IconReady`。

use super::{IconFetchCtx, IconFetchJob, IconReadyPayload, RepoCoord};
use crate::db::Database;
use crate::events::EventHub;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// 四路补图世代计数器集合：可独立构造（测试/多实例互不干扰），
/// [`IconLane::advance`] / [`IconLane::current`] 使用进程默认实例。
#[derive(Debug, Default)]
pub struct LaneGenerations {
    search: AtomicU64,
    trend: AtomicU64,
    starred: AtomicU64,
    launchpad: AtomicU64,
}

impl LaneGenerations {
    pub const fn new() -> Self {
        Self {
            search: AtomicU64::new(0),
            trend: AtomicU64::new(0),
            starred: AtomicU64::new(0),
            launchpad: AtomicU64::new(0),
        }
    }

    fn counter(&self, lane: IconLane) -> &AtomicU64 {
        match lane {
            IconLane::Search => &self.search,
            IconLane::Trend => &self.trend,
            IconLane::Starred => &self.starred,
            IconLane::Launchpad => &self.launchpad,
        }
    }

    /// 推进并返回 `lane` 的新世代。
    pub fn advance(&self, lane: IconLane) -> u64 {
        self.counter(lane).fetch_add(1, Ordering::SeqCst) + 1
    }

    /// `lane` 的当前世代。
    pub fn current(&self, lane: IconLane) -> u64 {
        self.counter(lane).load(Ordering::SeqCst)
    }
}

/// 进程默认世代实例：世代仅用于判定在途探测是否过期，单调推进在多实例间共享
/// 至多导致额外的过期抑制，不会误发事件。
static PROCESS_GENERATIONS: LaneGenerations = LaneGenerations::new();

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
    /// 推进并返回新世代（上一世代的在途探测随之停发）。
    pub fn advance(self) -> u64 {
        PROCESS_GENERATIONS.advance(self)
    }

    /// 当前世代。
    pub fn current(self) -> u64 {
        PROCESS_GENERATIONS.current(self)
    }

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
pub(super) fn stage_stream_hit_with(
    db: &Mutex<Database>,
    job: &IconFetchJob,
    url: &str,
    level: i32,
    current_gen: &dyn Fn() -> u64,
) -> Option<(String, i32)> {
    let (_, expected_gen) = IconLane::of(&job.ctx);
    let mut emit_target: Option<(String, i32)> = Some((url.to_string(), level));
    if let Ok(db) = db.lock() {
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
            selected_level,
            via,
        ));
    }
}

/// 解析或下载选中图标到本地磁盘目录并回写 `cache_file`，返回本地绝对路径。
async fn resolve_local_icon_path(
    db: &Mutex<Database>,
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
    let mut cached_fname =
        super::cache::cache_icon_url_shared(db, &client, &dir, selected_url, false).await;
    if cached_fname.is_none() {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        cached_fname =
            super::cache::cache_icon_url_shared(db, &client, &dir, selected_url, false).await;
    }
    let Some(fname) = cached_fname else {
        log::warn!(
            target: "icons",
            "stream icon local cache failed after retry id={} level={} url={}",
            job_id,
            selected_level,
            selected_url
        );
        return None;
    };
    if let Ok(guard) = db.lock() {
        let _ = guard.set_icon_cycle_selected(job_id, selected_level, selected_url, &fname);
    }
    Some(dir.join(fname))
}

/// `fetch_icons_stream` 命中回调（生产 adapter：落库 → 落盘 → 发射本地路径 `IconReadyPayload`）。
async fn emit_stream_hit(
    (db, hub, icons_dir): (Arc<Mutex<Database>>, EventHub, PathBuf),
    job: IconFetchJob,
    url: String,
    level: i32,
    via: String,
) {
    let (lane, expected_gen) = IconLane::of(&job.ctx);
    let Some((selected_url, selected_level)) =
        stage_stream_hit_with(&db, &job, &url, level, &|| lane.current())
    else {
        return;
    };
    let Some(local_path) =
        resolve_local_icon_path(&db, &icons_dir, &job.id, &selected_url, selected_level).await
    else {
        return;
    };
    if lane.current() != expected_gen {
        return;
    }
    hub.icon_ready(&super::icon_ready_payload(
        &job,
        local_path,
        selected_level,
        &via,
    ));
}

/// 按上下文所属通道后台派发补图流：通道世代被推进后，未开探的任务即止。
pub(crate) fn spawn_icon_fetch_lane(
    db: Arc<Mutex<Database>>,
    hub: &EventHub,
    icons_dir: PathBuf,
    ctx: IconFetchCtx,
    coords: Vec<RepoCoord>,
    token: Option<String>,
) {
    if coords.is_empty() {
        return;
    }
    let (lane, gen) = IconLane::of(&ctx);
    let jobs: Vec<IconFetchJob> = coords
        .into_iter()
        .map(|coord| coord.into_job(ctx.clone()))
        .collect();
    let cfg = crate::config::get_project_config().limits.icon_fetch;
    let should_stop: std::sync::Arc<dyn Fn() -> bool + Send + Sync> =
        std::sync::Arc::new(move || lane.current() != gen);
    let signals = crate::runtime::RuntimeSignals::current();
    let fut = super::fetch_icons_stream(
        (db, hub.clone(), icons_dir),
        jobs,
        token,
        cfg,
        emit_stream_hit,
        Some(should_stop),
    );
    tokio::spawn(async move {
        if let Some(sig) = signals {
            sig.scope(fut).await;
        } else {
            fut.await;
        }
    });
}

/// Star 列表补图：新查询推进世代（本页无需补图也推进，令上一查询的流停下），续拉页沿用。
pub(crate) fn spawn_starred_icon_stream(
    db: Arc<Mutex<Database>>,
    hub: &EventHub,
    icons_dir: PathBuf,
    coords: Vec<RepoCoord>,
    token: Option<String>,
    new_query: bool,
) {
    let gen = if new_query {
        IconLane::Starred.advance()
    } else {
        IconLane::Starred.current()
    };
    spawn_icon_fetch_lane(
        db,
        hub,
        icons_dir,
        IconFetchCtx::Starred { gen },
        coords,
        token,
    );
}

/// 广场补图：每次刷新推进世代（无缺图也推进，令上一轮在途补图停发）。
pub(crate) fn spawn_launchpad_icon_stream(
    db: Arc<Mutex<Database>>,
    hub: &EventHub,
    icons_dir: PathBuf,
    coords: Vec<RepoCoord>,
    token: Option<String>,
) {
    let gen = IconLane::Launchpad.advance();
    spawn_icon_fetch_lane(
        db,
        hub,
        icons_dir,
        IconFetchCtx::Launchpad { gen },
        coords,
        token,
    );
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
