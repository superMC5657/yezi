//! Instance-local in-flight request coalescing; a result is not a cache.
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::{Arc, Mutex};
use tokio::sync::{watch, Semaphore};

struct Entry<V> {
    loader: Semaphore,
    result: watch::Sender<Option<Arc<V>>>,
}

impl<V> Entry<V> {
    fn new() -> Self {
        Self {
            loader: Semaphore::new(1),
            result: watch::channel(None).0,
        }
    }
}

pub struct Flights<K: Eq + Hash, V> {
    map: Mutex<HashMap<K, Arc<Entry<V>>>>,
}

impl<K: Eq + Hash, V> Default for Flights<K, V> {
    fn default() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }
}

struct Attached<'a, K: Eq + Hash, V> {
    map: &'a Flights<K, V>,
    key: K,
    entry: Arc<Entry<V>>,
}

impl<K: Eq + Hash, V> Drop for Attached<'_, K, V> {
    fn drop(&mut self) {
        let mut map = self.map.map.lock().unwrap_or_else(|err| err.into_inner());
        if map.get(&self.key).is_some_and(|current| {
            Arc::ptr_eq(current, &self.entry) && Arc::strong_count(current) == 2
        }) {
            map.remove(&self.key);
        }
    }
}

impl<K: Eq + Hash + Clone, V> Flights<K, V> {
    fn attach(&self, key: K) -> Attached<'_, K, V> {
        let entry = self
            .map
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Entry::new()))
            .clone();
        Attached {
            map: self,
            key,
            entry,
        }
    }

    /// Observe an existing request without claiming its loader. Cancellation of the
    /// last producer closes the channel, so observers never keep a flight alive.
    pub async fn wait_if_running(&self, key: &K) {
        let Some(mut rx) = self
            .map
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .get(key)
            .map(|entry| entry.result.subscribe())
        else {
            return;
        };
        if rx.borrow().is_none() {
            let _ = rx.changed().await;
        }
    }

    /// Whichever caller holds the lease polls the loader. Dropping it releases the lease
    /// so a surviving caller can execute its own loader. Once published, even a business
    /// error is shared. No detached task can outlive the last caller.
    pub async fn run<F, Fut>(&self, key: K, load: F) -> Arc<V>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = V>,
    {
        let joined = self.attach(key);
        let mut result = joined.entry.result.subscribe();
        if let Some(value) = result.borrow().clone() {
            return value;
        }

        tokio::select! {
            biased;
            changed = result.changed() => {
                changed.expect("the joined entry owns the sender");
                result.borrow().as_ref().expect("published once").clone()
            }
            lease = joined.entry.loader.acquire() => {
                let _lease = lease.expect("leased only while the entry exists");
                if let Some(value) = result.borrow().clone() {
                    return value;
                }
                let value = Arc::new(load().await);
                joined.entry.result.send_replace(Some(value.clone()));
                value
            }
        }
    }
}

/// A finite set of typed endpoint tables, owned by a runtime or a catalog.
/// The tag distinguishes endpoint semantics even when their key/value types match.
#[derive(Default)]
pub struct FlightRegistry {
    slots: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl FlightRegistry {
    pub fn get<Tag, K, V>(&self) -> Arc<Flights<K, V>>
    where
        Tag: 'static,
        K: Eq + Hash + Send + Sync + 'static,
        V: Send + Sync + 'static,
    {
        let erased = self
            .slots
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .entry(TypeId::of::<(Tag, K, V)>())
            .or_insert_with(|| Arc::new(Flights::<K, V>::default()))
            .clone();
        erased
            .downcast::<Flights<K, V>>()
            .expect("key uniquely identifies its table")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::join_all;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[tokio::test]
    async fn ten_waiters_share_success_and_failure_then_clean_up() {
        let flights = Flights::default();
        let runs = AtomicUsize::new(0);
        for result in [Ok(42), Err("fixture error")] {
            let wave = (0..10).map(|_| {
                flights.run("test", || async {
                    runs.fetch_add(1, Ordering::SeqCst);
                    tokio::task::yield_now().await;
                    result
                })
            });
            let values = join_all(wave).await;
            assert!(values.iter().all(|v| **v == result));
            assert!(flights.map.lock().unwrap().is_empty());
        }
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn cancelling_owner_or_waiter_does_not_strand_peers() {
        let flights = Arc::new(Flights::default());
        let entered = Arc::new(Notify::new());
        let first = {
            let (flights, entered) = (flights.clone(), entered.clone());
            tokio::spawn(async move {
                flights
                    .run(5, || async {
                        entered.notify_one();
                        std::future::pending::<u32>().await
                    })
                    .await
            })
        };
        entered.notified().await;
        {
            let killed_waiter = flights.run(5, || async { 1 });
            tokio::pin!(killed_waiter);
            assert!(futures_util::poll!(&mut killed_waiter).is_pending());
        }
        let survivor = flights.run(5, || async { 9 });
        tokio::pin!(survivor);
        assert!(futures_util::poll!(&mut survivor).is_pending());
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        let second = tokio::time::timeout(std::time::Duration::from_secs(2), survivor)
            .await
            .unwrap();
        assert_eq!(*second, 9);
    }

    #[tokio::test]
    async fn last_participant_drops_the_loader_and_allows_a_new_generation() {
        struct LoaderGuard<'a>(&'a AtomicUsize);
        impl Drop for LoaderGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let flights = Flights::default();
        let dropped = AtomicUsize::new(0);
        let mut only = Box::pin(flights.run(7, || async {
            let _guard = LoaderGuard(&dropped);
            std::future::pending::<u32>().await
        }));
        assert!(futures_util::poll!(&mut only).is_pending());
        drop(only);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert!(flights.map.lock().unwrap().is_empty());
        assert_eq!(*flights.run(7, || async { 43 }).await, 43);
    }

    #[test]
    fn guard_cleanup_outside_tokio_and_registry_isolation() {
        let a = FlightRegistry::default();
        let b = FlightRegistry::default();
        let left = a.get::<(), u32, u32>();
        assert!(Arc::ptr_eq(&left, &a.get::<(), u32, u32>()));
        assert!(!Arc::ptr_eq(&left, &b.get::<(), u32, u32>()));
        let guard = left.attach(3);
        drop(guard);
        assert!(left.map.lock().unwrap().is_empty());
    }
}
