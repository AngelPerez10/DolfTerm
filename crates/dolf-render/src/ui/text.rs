//! The text layout cache: least-recently-used, bounded, keyed by style, string and maximum
//! width (whole DIPs), so a title trimmed at two widths is cached once per width.
//!
//! The strings are UI text (tab titles, folder names) and are never logged.

use std::collections::HashMap;
use std::fmt;

use crate::ui::TextStyle;

/// Layouts kept by `UiRenderer`.
pub(crate) const CACHE_CAPACITY: usize = 512;

/// Maximum width key of a layout that is never trimmed (`Canvas::measure`).
pub(crate) const UNBOUNDED: u32 = u32::MAX;

struct Slot<V> {
    key: (TextStyle, u32),
    text: Box<str>,
    value: V,
    /// Value of `LayoutCache::clock` when the entry was last used.
    used: u64,
}

/// A bounded map from `(TextStyle, string, max width)` to `V`, evicting the least recently used
/// entry when full. Lookups by `&str` do not allocate.
pub(crate) struct LayoutCache<V> {
    /// Index into `slots`, grouped by (style, width), then by string.
    index: HashMap<(TextStyle, u32), HashMap<Box<str>, usize>>,
    /// At most `capacity` entries; an evicted slot is reused in place.
    slots: Vec<Slot<V>>,
    capacity: usize,
    clock: u64,
}

impl<V> fmt::Debug for LayoutCache<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only sizes: the keys are UI text.
        f.debug_struct("LayoutCache")
            .field("len", &self.slots.len())
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl<V> LayoutCache<V> {
    pub(crate) fn new(capacity: usize) -> LayoutCache<V> {
        LayoutCache {
            index: HashMap::new(),
            slots: Vec::new(),
            capacity: capacity.max(1),
            clock: 0,
        }
    }

    /// Number of cached entries (tests and the `test-support` hook only).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// The entry for the key, created with `make` on a miss (replacing the least recently used
    /// entry if the cache is full). A failing `make` leaves the cache unchanged.
    pub(crate) fn get_or_try_insert<E>(
        &mut self,
        style: TextStyle,
        width: u32,
        s: &str,
        make: impl FnOnce() -> Result<V, E>,
    ) -> Result<&V, E> {
        self.clock += 1;
        let key = (style, width);
        let found = self.index.get(&key).and_then(|group| group.get(s)).copied();
        let i = if let Some(i) = found {
            i
        } else {
            let slot = Slot {
                key,
                text: s.into(),
                value: make()?,
                used: 0,
            };
            let i = if self.slots.len() < self.capacity {
                self.slots.push(slot);
                self.slots.len() - 1
            } else {
                let i = self.oldest();
                let old = std::mem::replace(&mut self.slots[i], slot);
                self.unindex(old.key, &old.text);
                i
            };
            self.index.entry(key).or_default().insert(s.into(), i);
            i
        };
        let slot = &mut self.slots[i];
        slot.used = self.clock;
        Ok(&slot.value)
    }

    /// The slot used least recently. Linear in the number of entries, and only run on a miss
    /// with a full cache (which is never empty).
    fn oldest(&self) -> usize {
        self.slots
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| slot.used)
            .map_or(0, |(i, _)| i)
    }

    fn unindex(&mut self, key: (TextStyle, u32), text: &str) {
        if let Some(group) = self.index.get_mut(&key) {
            group.remove(text);
            if group.is_empty() {
                self.index.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutCache;
    use crate::ui::TextStyle;

    fn get(cache: &mut LayoutCache<u32>, s: &str, width: u32, value: u32) -> u32 {
        *cache
            .get_or_try_insert::<()>(TextStyle::Body, width, s, || Ok(value))
            .unwrap_or_else(|()| panic!("insert failed"))
    }

    #[test]
    fn hits_return_the_cached_value() {
        let mut c = LayoutCache::new(4);
        assert_eq!(get(&mut c, "a", 10, 1), 1);
        assert_eq!(get(&mut c, "a", 10, 2), 1);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn style_and_width_are_part_of_the_key() {
        let mut c = LayoutCache::new(4);
        assert_eq!(get(&mut c, "a", 10, 1), 1);
        assert_eq!(get(&mut c, "a", 11, 2), 2);
        let v = c.get_or_try_insert::<()>(TextStyle::Small, 10, "a", || Ok(3));
        assert_eq!(v.copied(), Ok(3));
        assert_eq!(c.len(), 3);
    }

    #[test]
    fn the_least_recently_used_entry_is_evicted() {
        let mut c = LayoutCache::new(2);
        get(&mut c, "a", 1, 1);
        get(&mut c, "b", 1, 2);
        // Touch "a": "b" is now the oldest.
        get(&mut c, "a", 1, 0);
        get(&mut c, "c", 1, 3);
        assert_eq!(c.len(), 2);
        assert_eq!(get(&mut c, "a", 1, 9), 1);
        assert_eq!(get(&mut c, "c", 1, 9), 3);
        // "b" was evicted, so it is created again.
        assert_eq!(get(&mut c, "b", 1, 9), 9);
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn a_failed_insert_changes_nothing() {
        let mut c = LayoutCache::<u32>::new(2);
        get(&mut c, "a", 1, 1);
        get(&mut c, "b", 1, 2);
        assert!(
            c.get_or_try_insert(TextStyle::Body, 1, "c", || Err(()))
                .is_err()
        );
        assert_eq!(c.len(), 2);
        assert_eq!(get(&mut c, "a", 1, 9), 1);
        assert_eq!(get(&mut c, "b", 1, 9), 2);
    }

    #[test]
    fn the_cache_never_exceeds_its_capacity() {
        let mut c = LayoutCache::new(8);
        for i in 0..100 {
            get(&mut c, &i.to_string(), i % 3, i);
            assert!(c.len() <= 8);
        }
        assert_eq!(c.len(), 8);
    }
}
