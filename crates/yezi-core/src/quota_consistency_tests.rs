use crate::models::HostQuotaEvent;
use crate::runtime::{BootstrapOptions, CoreRuntime};
use std::sync::Arc;

fn runtime(dir: &std::path::Path) -> Arc<CoreRuntime> {
    let mut options = BootstrapOptions::new(tokio::runtime::Handle::current());
    options.data_dir = Some(dir.to_path_buf());
    options.background_tasks = false;
    options.register_protocol = false;
    options.init_logger = false;
    CoreRuntime::bootstrap(options).unwrap()
}

fn quota(host: &str, remaining: u32) -> HostQuotaEvent {
    serde_json::from_value(serde_json::json!({
        "host": host,
        "rate_limit_remaining": remaining,
        "rate_limit_limit": 6000,
        "rate_limit_reset": 2_000_000_000_i64,
    }))
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn quota_fifty_observations_are_immediate_before_sqlite() {
    let directory = tempfile::tempdir().unwrap();
    let rt = runtime(directory.path());
    let mut events = rt.events.subscribe();
    let mut immediate = Vec::new();
    for remaining in (51..=100).rev() {
        rt.state
            .signals
            .notify_rate_limit_event(quota("github.com", remaining));
        if let Ok(crate::events::CoreEvent::QuotaUpdated(ev)) = events.try_recv() {
            immediate.push(ev.rate_limit_remaining.unwrap());
        }
    }
    let db_rows = rt.state.db().unwrap().list_host_quotas().unwrap();
    let shown = rt.resync_snapshot().host_quotas.unwrap();
    eprintln!(
        "YEZI36_QUOTA_BURST observations=50 immediate={} sqlite_rows={} latest={:?}",
        immediate.len(),
        db_rows.len(),
        shown[0].rate_limit_remaining,
    );
    assert_eq!(
        shown[0].rate_limit_remaining,
        Some(51),
        "current memory snapshot"
    );
    assert!(
        db_rows.is_empty(),
        "no SQLite writes while the clock is paused"
    );
    assert_eq!(
        immediate,
        (51..=100).rev().collect::<Vec<_>>(),
        "every observation broadcasts before any worker is polled"
    );
}

use crate::event_stream::{BridgedEvent, CoreEventStream};
use crate::events::CoreEvent;
use std::path::Path;
use std::time::Duration;

const PERIOD: Duration = Duration::from_millis(1_500);

/// A live GitHub identity transition clears both wire aliases before delivering
/// any auth notification. Existing auth/isolation contracts assert that exact
/// sequence instead of filtering away unrelated events or hidden extra clears.
pub(crate) async fn assert_github_quota_tombstones(
    events: &mut crate::events::EventRecorder,
    timeout: Duration,
) {
    for host in ["api.github.com", "github.com"] {
        let event = events.recv_timeout(timeout).await;
        assert!(
            matches!(event, Some(CoreEvent::QuotaUpdated(row))
                if row.host == host
                    && row.rate_limit_remaining.is_none()
                    && row.rate_limit_limit.is_none()
                    && row.rate_limit_reset.is_none()),
            "expected full clear for {host}"
        );
    }
}

struct KeepClock(tokio::task::JoinHandle<()>);
impl KeepClock {
    fn running() -> Self {
        // Explicit advances are the only clock movements even while SQLite is on
        // a blocking worker and the single-thread executor otherwise goes idle.
        Self(tokio::spawn(async {
            loop {
                tokio::task::yield_now().await;
            }
        }))
    }
}
impl Drop for KeepClock {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !condition() {
        assert!(
            std::time::Instant::now() < deadline,
            "SQLite deadline exceeded"
        );
        tokio::task::yield_now().await;
    }
}

fn shown(rt: &CoreRuntime, host: &str) -> Option<u32> {
    rt.network()
        .list_host_quotas()
        .unwrap()
        .into_iter()
        .find(|row| row.host == host)
        .and_then(|row| row.rate_limit_remaining)
}

fn stored(rt: &CoreRuntime, host: &str) -> Option<u32> {
    rt.state
        .db
        .try_lock()
        .ok()?
        .list_host_quotas()
        .unwrap()
        .into_iter()
        .find(|row| row.host == host)
        .and_then(|row| row.rate_limit_remaining)
}

fn wal_commits(data_dir: &Path) -> usize {
    let data = match std::fs::read(data_dir.join("yezi.db-wal")) {
        Ok(bytes) if bytes.len() >= 32 => bytes,
        _ => return 0,
    };
    let page = u32::from_be_bytes(data[8..12].try_into().unwrap()) as usize;
    data[32..]
        .chunks_exact(page + 24)
        .filter(|frame| u32::from_be_bytes(frame[4..8].try_into().unwrap()) != 0)
        .count()
}

#[tokio::test(start_paused = true)]
async fn quota_fifty_updates_snapshot_lag_wal_and_restart() {
    let _clock = KeepClock::running();
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    rt.state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA wal_autocheckpoint=0")
        .unwrap();
    tokio::task::yield_now().await; // establish the first monotonic tick
    let commits_before = wal_commits(dir.path());
    let initial = tokio::time::Instant::now();
    let mut events = rt.events.subscribe();
    let mut lagging = CoreEventStream::new(rt.clone());
    for _ in 0..crate::events::EventHub::DEFAULT_CAPACITY + 1 {
        rt.events.emit(CoreEvent::AffinityUpdated);
    }
    // Another reader starts at the real live publication boundary.
    // Drain the intentional lag from the direct recorder, not from the stream.
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
    ));
    while events.try_recv().is_ok() {}
    for remaining in (51..=100).rev() {
        let host = if remaining % 2 == 0 {
            "github.com"
        } else {
            "codeberg.org"
        };
        rt.state
            .signals
            .notify_rate_limit_event(quota(host, remaining));
        assert!(matches!(events.try_recv(), Ok(CoreEvent::QuotaUpdated(row))
            if row.host == host && row.rate_limit_remaining == Some(remaining)));
    }
    assert_eq!(wal_commits(dir.path()), commits_before);
    assert_eq!(shown(&rt, "github.com"), Some(52));
    let startup = rt.startup_snapshot(None).await.unwrap();
    assert_eq!(
        startup
            .host_quotas
            .unwrap()
            .into_iter()
            .find(|r| r.host == "codeberg.org")
            .unwrap()
            .rate_limit_remaining,
        Some(51)
    );
    // The post-cut callback is the real 02 boundary: both observations are in
    // the new broadcast queue and in the authoritative snapshot. They must not
    // replay older values over the latest already-applied snapshot.
    let Some(BridgedEvent::Resync { snapshot, .. }) = lagging
        .next(|_| {
            rt.state
                .signals
                .notify_rate_limit_event(quota("github.com", 50));
            rt.state
                .signals
                .notify_rate_limit_event(quota("github.com", 49));
        })
        .await
    else {
        panic!("expected forced Lagged recovery")
    };
    assert_eq!(
        snapshot
            .host_quotas
            .unwrap()
            .into_iter()
            .find(|r| r.host == "github.com")
            .unwrap()
            .rate_limit_remaining,
        Some(49)
    );
    assert!(
        lagging.try_event().is_none(),
        "pre-snapshot post-cut frames cannot regress the recovering shell"
    );
    assert_eq!(
        tokio::time::Instant::now(),
        initial,
        "snapshots did not advance the paused clock"
    );
    assert!(stored(&rt, "github.com").is_none());
    tokio::time::advance(PERIOD).await;
    wait(|| stored(&rt, "github.com") == Some(49)).await;
    assert_eq!(wal_commits(dir.path()) - commits_before, 1);
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 48));
    assert!(rt.shutdown().await);
    assert!(wal_commits(dir.path()) - commits_before <= 2);
    eprintln!(
        "YEZI36_QUOTA_WAL immediate=50 commits={} lag_before_flush=true",
        wal_commits(dir.path()) - commits_before
    );
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 47));
    assert_eq!(
        shown(&rt, "github.com"),
        Some(48),
        "the closed receiver no longer accepts observations"
    );
    drop(lagging);
    drop(rt);
    let reopened = runtime(dir.path());
    assert_eq!(shown(&reopened, "github.com"), Some(48));
    assert_eq!(shown(&reopened, "codeberg.org"), Some(51));
    assert!(reopened.shutdown().await);
}

#[tokio::test(start_paused = true)]
async fn quota_write_in_progress_does_not_block_updates_or_starve_periodic_flushes() {
    let _clock = KeepClock::running();
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    assert_eq!(shown(&rt, "github.com"), None); // initialized memory baseline
    tokio::task::yield_now().await;
    let blocker = rusqlite::Connection::open(dir.path().join("yezi.db")).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 100));
    tokio::time::advance(PERIOD).await;
    wait(|| rt.state.db.try_lock().is_err()).await;
    let mut events = rt.events.subscribe();
    // Wake the signal channel repeatedly without ever relying on an idle gap.
    for i in (60..100).rev() {
        rt.state
            .signals
            .notify_rate_limit_event(quota("github.com", i));
        assert!(
            matches!(events.try_recv(), Ok(CoreEvent::QuotaUpdated(row)) if row.rate_limit_remaining == Some(i))
        );
    }
    assert_eq!(shown(&rt, "github.com"), Some(60));
    blocker.execute_batch("COMMIT").unwrap();
    wait(|| stored(&rt, "github.com") == Some(100)).await;
    // Keep delivering in the next period, including immediately before the tick.
    for i in (50..60).rev() {
        rt.state
            .signals
            .notify_rate_limit_event(quota("github.com", i));
        tokio::time::advance(Duration::from_millis(100)).await;
    }
    assert_eq!(stored(&rt, "github.com"), Some(100));
    tokio::time::advance(Duration::from_millis(500)).await;
    wait(|| stored(&rt, "github.com") == Some(50)).await;
    assert!(rt.shutdown().await);
}

fn user(login: &str) -> crate::oauth::OAuthUser {
    crate::oauth::OAuthUser {
        login: login.into(),
        avatar_url: String::new(),
        has_list_scope: false,
        has_org_scope: false,
        is_expired: false,
    }
}

#[tokio::test(start_paused = true)]
async fn quota_reopened_account_does_not_recover_pre_logout_github_rows() {
    let _clock = KeepClock::running();
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    {
        let db = rt.state.db().unwrap();
        db.conn().execute_batch("INSERT INTO host_tokens(host,token,updated_at) VALUES ('github.com','local-fixture-pat',0)").unwrap();
    }
    crate::services::oauth::store_oauth_login(&rt.state, "fixture-a", Some(&user("same"))).unwrap();
    tokio::task::yield_now().await;
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 77));
    rt.state
        .signals
        .notify_rate_limit_event(quota("codeberg.org", 27));
    tokio::time::advance(PERIOD).await;
    wait(|| stored(&rt, "github.com") == Some(77)).await;
    assert!(rt.shutdown().await);
    drop(rt);

    let rt = runtime(dir.path());
    assert_eq!(
        shown(&rt, "github.com"),
        Some(77),
        "same persisted session can recover its own quota"
    );
    assert_eq!(shown(&rt, "codeberg.org"), Some(27));
    // This old-account observation is accepted into the worker but not flushed
    // before logout. Shutdown must not store it under the fallback principal.
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 76));
    let mut events = rt.events.subscribe();
    let fallback = crate::services::oauth::revoke_manual_oauth_session(&rt.state).unwrap();
    assert_eq!(fallback.as_deref(), Some("local-fixture-pat"));
    assert!(
        matches!(events.try_recv(), Ok(CoreEvent::QuotaUpdated(row)) if row.rate_limit_remaining.is_none())
    );
    assert!(
        matches!(events.try_recv(), Ok(CoreEvent::QuotaUpdated(row)) if row.host == "github.com" && row.rate_limit_remaining.is_none())
    );
    assert_eq!(shown(&rt, "github.com"), None);
    assert!(rt.shutdown().await);
    drop(rt);

    let rt = runtime(dir.path());
    assert_eq!(
        shown(&rt, "github.com"),
        None,
        "A was durably masked across logout/restart"
    );
    assert_eq!(shown(&rt, "codeberg.org"), Some(27));
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 67));
    assert_eq!(
        shown(&rt, "github.com"),
        Some(67),
        "the current fallback keeps its own observations"
    );
    crate::services::oauth::store_oauth_login(&rt.state, "fixture-a", Some(&user("same"))).unwrap();
    assert_eq!(
        shown(&rt, "github.com"),
        None,
        "same login and token in a new session must not resurrect old rows"
    );
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 88));
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(dir.path());
    assert_eq!(shown(&rt, "github.com"), Some(88));
    assert!(rt.shutdown().await);
}

#[tokio::test]
async fn quota_actual_anonymous_http_rejects_out_of_order_and_ended_generations() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::{mpsc, oneshot};
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let cfg = || {
        let mut s = yezi_net::executor::HttpRequestSpec::api_get();
        s.observe_host_quota = Some("github.com");
        s.total_timeout = Duration::from_secs(2);
        s
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/quota", listener.local_addr().unwrap());
    let (hit_tx, mut hit_rx) = mpsc::channel(4);
    let server = tokio::spawn(async move {
        for _ in 0..4 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let hit = hit_tx.clone();
            tokio::spawn(async move {
                // Consume only ordinary bounded HTTP framing. No credentials
                // are sent, inspected, stored or logged by this fixture.
                let mut suffix = [0u8; 4];
                for _ in 0..4096 {
                    suffix.rotate_left(1);
                    socket.read_exact(&mut suffix[3..]).await.unwrap();
                    if &suffix == b"\r\n\r\n" {
                        break;
                    }
                }
                let (answer, remaining) = oneshot::channel::<u32>();
                hit.send(answer).await.unwrap();
                let remaining = remaining.await.unwrap();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\nx-ratelimit-limit: 6000\r\nx-ratelimit-remaining: {remaining}\r\nx-ratelimit-reset: 2000000000\r\n\r\n{{}}");
                socket.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    let headers = reqwest::header::HeaderMap::new();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let send = || {
        let (rt, url, headers, client) = (rt.clone(), url.clone(), headers.clone(), client.clone());
        tokio::spawn(async move {
            rt.scope(yezi_net::executor::HttpExecutor::get_with_client(
                cfg(),
                &client,
                &url,
                &headers,
                |_| {},
            ))
            .await
            .result
            .unwrap();
        })
    };
    let a = send();
    let a_old = tokio::time::timeout(Duration::from_secs(5), hit_rx.recv())
        .await
        .unwrap()
        .unwrap();
    let newer = send();
    tokio::time::timeout(Duration::from_secs(5), hit_rx.recv())
        .await
        .unwrap()
        .unwrap()
        .send(90)
        .unwrap();
    newer.await.unwrap();
    a_old.send(10).unwrap();
    a.await.unwrap();
    assert_eq!(shown(&rt, "github.com"), Some(90));

    let a = send();
    let old_account = tokio::time::timeout(Duration::from_secs(5), hit_rx.recv())
        .await
        .unwrap()
        .unwrap();
    crate::services::oauth::revoke_manual_oauth_session(&rt.state).unwrap();
    let b = send();
    tokio::time::timeout(Duration::from_secs(5), hit_rx.recv())
        .await
        .unwrap()
        .unwrap()
        .send(80)
        .unwrap();
    b.await.unwrap();
    old_account.send(1).unwrap();
    a.await.unwrap();
    server.await.unwrap();
    assert_eq!(shown(&rt, "github.com"), Some(80));
    let mut next_window = quota("GITHUB.COM", 500);
    next_window.rate_limit_reset = Some(2_000_000_001);
    rt.state.signals.notify_rate_limit_event(next_window);
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 2));
    assert_eq!(shown(&rt, "github.com"), Some(500));
    assert!(rt.shutdown().await);
}

#[tokio::test(start_paused = true)]
async fn quota_period_retries_a_failed_sqlite_transaction_without_new_events() {
    let _clock = KeepClock::running();
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    {
        let db = rt.state.db().unwrap();
        db.conn().busy_timeout(Duration::from_millis(250)).unwrap();
        db.conn()
            .execute_batch("PRAGMA wal_autocheckpoint=0")
            .unwrap();
    }
    tokio::task::yield_now().await;
    let before = wal_commits(dir.path());
    let external = rusqlite::Connection::open(dir.path().join("yezi.db")).unwrap();
    external.execute_batch("BEGIN IMMEDIATE").unwrap();
    rt.state
        .signals
        .notify_rate_limit_event(quota("a.fixture", 35));
    rt.state
        .signals
        .notify_rate_limit_event(quota("b.fixture", 73));
    assert_eq!(shown(&rt, "a.fixture"), Some(35));
    tokio::time::advance(PERIOD).await;
    wait(|| rt.state.db.try_lock().is_err()).await; // observed actual writer during SQLITE_BUSY
    wait(|| rt.state.db.try_lock().is_ok()).await; // waited out busy_timeout, not virtual clock
    assert_eq!(wal_commits(dir.path()), before);
    assert_eq!(shown(&rt, "b.fixture"), Some(73));
    external.execute_batch("ROLLBACK").unwrap();
    tokio::time::advance(PERIOD).await;
    wait(|| stored(&rt, "b.fixture") == Some(73)).await;
    assert_eq!(stored(&rt, "a.fixture"), Some(35));
    assert_eq!(wal_commits(dir.path()) - before, 1);
    assert!(rt.shutdown().await);
}

#[tokio::test(start_paused = true)]
async fn quota_upgraded_oauth_profile_persists_fresh_observations_without_relogin() {
    let _clock = KeepClock::running();
    let dir = tempfile::tempdir().unwrap();
    {
        let db = crate::db::Database::open(dir.path().join("yezi.db")).unwrap();
        db.set_setting(crate::oauth::SETTING_OAUTH_TOKEN, "saved-legacy-token")
            .unwrap();
        db.conn().execute_batch("INSERT INTO host_tokens(host, token, rate_limit_remaining, rate_limit_limit, updated_at)
            VALUES ('github.com', '', 456, 6000, 0)").unwrap();
    }
    let rt = runtime(dir.path());
    assert_eq!(
        shown(&rt, "github.com"),
        None,
        "legacy rows have no proof of account ownership"
    );
    rt.state
        .signals
        .notify_rate_limit_event(quota("github.com", 222));
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(dir.path());
    assert_eq!(shown(&rt, "github.com"), Some(222));
    assert!(rt.shutdown().await);
}
