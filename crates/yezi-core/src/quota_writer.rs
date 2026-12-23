//! Runtime-owned deferred writes; the accepted observation has already been published.
use crate::db::Database;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{interval_at, Instant, MissedTickBehavior};
use yezi_net::lifecycle::CancellationToken;
use yezi_net::signals::{QuotaWrite, RuntimeSignals};

const PERIOD: Duration = Duration::from_millis(1_500);
type Dirty = BTreeMap<String, QuotaWrite>;

fn receive(dirty: &mut Dirty, item: QuotaWrite) {
    dirty.insert(item.event.host.clone(), item);
}

async fn flush(db: &Arc<Mutex<Database>>, signals: &RuntimeSignals, dirty: &mut Dirty) -> bool {
    if dirty.is_empty() {
        return true;
    }
    let batch: Vec<_> = dirty.values().cloned().collect();
    let (db, signals) = (Arc::clone(db), signals.clone());
    let outcome = tokio::task::spawn_blocking(move || {
        let db = db
            .lock()
            .map_err(|_| "quota SQLite lock poisoned".to_owned())?;
        // Credential mutations share this DB lock. Exclude stale accepted A rows
        // even if a session changed after the worker copied the batch.
        let rows = batch
            .iter()
            .filter(|row| {
                row.oauth_generation
                    .is_none_or(|gen| signals.is_auth_generation(gen))
            })
            .map(|row| row.event.clone())
            .collect::<Vec<_>>();
        db.update_host_rate_limit_batch(&rows)
            .map_err(|error| error.to_string())?;
        Ok::<_, String>(batch)
    })
    .await;
    match outcome {
        Ok(Ok(batch)) => {
            for item in batch {
                if dirty
                    .get(&item.event.host)
                    .is_some_and(|current| current.event.revision == item.event.revision)
                {
                    dirty.remove(&item.event.host);
                }
            }
            true
        }
        Ok(Err(_)) | Err(_) => false,
    }
}

pub async fn run(
    mut rx: mpsc::UnboundedReceiver<QuotaWrite>,
    stop: CancellationToken,
    db: Arc<Mutex<Database>>,
    signals: RuntimeSignals,
) {
    let mut tick = interval_at(Instant::now() + PERIOD, PERIOD);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut dirty = Dirty::new();
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => {
                // 34 keeps this processor open until background/durable producers drain.
                rx.close();
                break;
            }
            _ = tick.tick() => {
                // Include the backlog present at the tick, without starving the
                // deadline if producers are continuously appending newer work.
                for _ in 0..rx.len() {
                    if let Ok(item) = rx.try_recv() { receive(&mut dirty, item); }
                    else { break; }
                }
                if !flush(&db, &signals, &mut dirty).await {
                    log::warn!(target: "quota", "quota batch write failed; dirty_hosts={}", dirty.len());
                }
            }
            item = rx.recv() => {
                if let Some(item) = item { receive(&mut dirty, item); }
                else { break; }
            }
        }
    }
    while let Some(item) = rx.recv().await {
        receive(&mut dirty, item);
    }
    if !flush(&db, &signals, &mut dirty).await {
        log::error!(target: "quota", "quota shutdown batch not persisted; dirty_hosts={}", dirty.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::EventHub;
    use crate::models::HostQuotaEvent;

    #[tokio::test]
    async fn real_batch_failure_rolls_back_all_hosts_and_retries_the_same_dirty_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quota.sqlite");
        let db = Arc::new(Mutex::new(Database::open(&path).unwrap()));
        let signals = RuntimeSignals::with_hub(Arc::new(EventHub::default()));
        let mut dirty = Dirty::new();
        for (host, remaining, revision) in [("a.fixture", 33, 1), ("z.fixture", 77, 2)] {
            receive(
                &mut dirty,
                QuotaWrite {
                    oauth_generation: None,
                    event: HostQuotaEvent {
                        resource: Default::default(),
                        host: host.into(),
                        rate_limit_remaining: Some(remaining),
                        rate_limit_limit: Some(100),
                        rate_limit_reset: None,
                        revision,
                    },
                },
            );
        }
        db.lock()
            .unwrap()
            .conn()
            .execute_batch(
                "CREATE TRIGGER fail_last_host BEFORE INSERT ON host_tokens
             WHEN NEW.host = 'z.fixture'
             BEGIN SELECT RAISE(ABORT,'quota retry fixture'); END;",
            )
            .unwrap();
        assert!(!flush(&db, &signals, &mut dirty).await);
        assert_eq!(
            dirty
                .values()
                .map(|item| item.event.revision)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        let reader = Database::open(&path).unwrap();
        assert!(
            reader.list_host_quotas().unwrap().is_empty(),
            "first host must not leak a partial commit"
        );
        db.lock()
            .unwrap()
            .conn()
            .execute_batch("DROP TRIGGER fail_last_host")
            .unwrap();
        assert!(flush(&db, &signals, &mut dirty).await);
        assert!(dirty.is_empty());
        assert_eq!(
            reader
                .list_host_quotas()
                .unwrap()
                .into_iter()
                .map(|row| row.rate_limit_remaining.unwrap())
                .collect::<Vec<_>>(),
            [33, 77],
        );
        eprintln!(
            "YEZI36_SQLITE_RETRY failed_batch_rows=0 kept_versions=2 successful_retry_rows=2"
        );
    }
}
