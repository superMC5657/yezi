use std::{
    collections::{BTreeMap, HashMap},
    hash::Hash,
};

/// Tracks access order without scanning the full cache on repeated paints.
pub(in crate::stores) struct Recency<K> {
    stamps: HashMap<K, u64>,
    oldest_first: BTreeMap<u64, K>,
    clock: u64,
}

impl<K> Default for Recency<K> {
    fn default() -> Self {
        Self {
            stamps: HashMap::new(),
            oldest_first: BTreeMap::new(),
            clock: 0,
        }
    }
}

impl<K: Clone + Eq + Hash> Recency<K> {
    pub(in crate::stores) fn touch(&mut self, key: &K) {
        let previous = self.stamps.get_mut(key);
        if previous.as_ref().is_some_and(|stamp| **stamp == self.clock) {
            return;
        }
        self.clock += 1;
        let key = match previous {
            Some(stamp) => {
                let owned = self.oldest_first.remove(stamp).expect("tracked key");
                *stamp = self.clock;
                owned
            }
            None => {
                self.stamps.insert(key.clone(), self.clock);
                key.clone()
            }
        };
        self.oldest_first.insert(self.clock, key);
    }

    pub(in crate::stores) fn remove(&mut self, key: &K) {
        if let Some(stamp) = self.stamps.remove(key) {
            self.oldest_first.remove(&stamp);
        }
    }

    pub(in crate::stores) fn pop_oldest(&mut self) -> Option<K> {
        let (_, key) = self.oldest_first.pop_first()?;
        self.stamps.remove(&key);
        Some(key)
    }

    pub(super) fn into_oldest(self) -> impl Iterator<Item = K> {
        self.oldest_first.into_values()
    }
}
