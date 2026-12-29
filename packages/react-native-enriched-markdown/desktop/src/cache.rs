//! A bounded cache that forgets what was not asked for lately.

use std::collections::HashMap;
use std::sync::Arc;

struct Entry<K, V> {
    key: K,
    value: Arc<V>,
    bytes: usize,
}

/// Two maps: what was used since the last turn, and what was used the turn
/// before. A turn ends once the first holds `budget` bytes, and drops the second.
/// Callers hash their own keys, so a lookup never builds one.
pub struct TwoGenerations<K, V> {
    current: Option<HashMap<u64, Entry<K, V>>>,
    previous: Option<HashMap<u64, Entry<K, V>>>,
    bytes: usize,
    budget: usize,
}

impl<K, V> TwoGenerations<K, V> {
    pub const fn new(budget: usize) -> Self {
        Self {
            current: None,
            previous: None,
            bytes: 0,
            budget,
        }
    }

    pub fn get(&mut self, hash: u64, is_same: impl Fn(&K) -> bool) -> Option<Arc<V>> {
        if let Some(entry) = self.current.as_ref().and_then(|map| map.get(&hash)) {
            return is_same(&entry.key).then(|| entry.value.clone());
        }
        let entry = self.previous.as_mut()?.remove(&hash)?;
        let found = is_same(&entry.key).then(|| entry.value.clone());
        if found.is_some() {
            self.keep(hash, entry);
        }
        found
    }

    pub fn insert(&mut self, hash: u64, key: K, value: Arc<V>, bytes: usize) {
        self.keep(hash, Entry { key, value, bytes });
    }

    fn keep(&mut self, hash: u64, entry: Entry<K, V>) {
        if self.bytes > 0 && self.bytes + entry.bytes > self.budget {
            self.previous = self.current.take();
            self.bytes = 0;
        }
        self.bytes += entry.bytes;
        if let Some(replaced) = self
            .current
            .get_or_insert_with(HashMap::new)
            .insert(hash, entry)
        {
            self.bytes -= replaced.bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached(cache: &mut TwoGenerations<u32, u32>, key: u32) -> Option<u32> {
        cache.get(u64::from(key), |kept| *kept == key).map(|v| *v)
    }

    #[test]
    fn keeps_what_is_used_and_drops_the_rest() {
        let mut cache = TwoGenerations::new(100);
        for key in 0..6 {
            cache.insert(u64::from(key), key, Arc::new(key * 10), 40);
            // The first entry is asked for all along.
            assert_eq!(cached(&mut cache, 0), Some(0));
        }
        assert_eq!(cached(&mut cache, 5), Some(50));
        assert_eq!(cached(&mut cache, 1), None);
    }

    #[test]
    fn a_hash_shared_by_two_keys_never_returns_the_other_value() {
        let mut cache = TwoGenerations::new(100);
        cache.insert(1, "one", Arc::new(1), 10);
        assert!(cache.get(1, |key| *key == "two").is_none());
    }
}
