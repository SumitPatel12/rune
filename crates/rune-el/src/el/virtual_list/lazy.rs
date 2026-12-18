//! Versioned lists with an inverse key function keep dense geometry but sparse identity.
//! Empty slots have never been visited and must be populated before mounting a row.
use super::{GridRowMap, OptExtent, Places, RowExtentIndex, RowKey, VirtualList};
use crate::{el::virtual_rows::RowSource, states::StatesRef};
use std::{mem, ops::Range, rc::Rc};

// Leave bounded headroom for small appends. Never double a million-row buffer.
fn slots<T: Clone>(mut storage: Vec<T>, count: usize, value: T) -> Vec<T> {
    if storage.capacity() < count {
        storage.reserve_exact(count - storage.len() + (count / 16).min(1024));
    }
    storage.resize(count, value);
    storage
}

impl VirtualList {
    #[doc(hidden)]
    pub fn indexed_source(&self) -> Option<Rc<RowSource>> {
        if !self.lazy_keys {
            return None;
        }
        self.selection.pins.source()?.rebuild().cloned()
    }

    #[doc(hidden)]
    pub fn meet_selector(&mut self, state: StatesRef<'_>, selector: &str) {
        let Some(rows) = self.indexed_source() else {
            return;
        };
        for key in std::iter::once(selector).chain(selector.split('/').filter(|k| *k != selector)) {
            if !key.is_empty()
                && self.index_of(key).is_none()
                && let Some(i) = rows.lookup(state, key)
            {
                self.meet_keys(&rows, state, i..i + 1);
            }
        }
    }

    #[doc(hidden)]
    pub fn meet_window(
        &mut self,
        rows: &RowSource,
        state: StatesRef<'_>,
        offset: f64,
        pinned: bool,
    ) {
        let max = self.camera_max_offset();
        let (start, end) = self.overscan(if pinned { max } else { offset.min(max) });
        self.meet_keys(rows, state, start..end);
    }

    #[doc(hidden)]
    pub fn meet_keys(&mut self, rows: &RowSource, state: StatesRef<'_>, range: Range<usize>) {
        let end = range.end.min(self.keys.len()).min(rows.count);
        let mut i = range.start;
        let mut batch = Vec::new();
        while i < end {
            if !self.keys[i].is_empty() {
                i += 1;
                continue;
            }
            let start = i;
            while i < end && self.keys[i].is_empty() {
                i += 1;
            }
            if i == start + 1 {
                self.install_key(start, rows.key_at(state, start));
            } else {
                rows.collect_keys_range_into(state, start..i, &mut batch);
                for (slot, key) in (start..i).zip(batch.drain(..)) {
                    self.install_key(slot, key);
                }
            }
        }
    }

    fn install_key(&mut self, slot: usize, mut key: RowKey) {
        assert!(!key.is_empty(), "virtual_row_index requires nonempty keys");
        if self.index_of(&key).is_some() {
            key = self.duplicate_key(&key);
        }
        self.keys[slot] = key;
        self.places.insert(&self.keys, &self.keys[slot], slot);
    }

    // Invalid duplicate sources can be encountered one row at a time. Bracket a
    // free suffix in logarithmic probes without retaining counters on valid lists.
    #[cold]
    fn duplicate_key(&self, original: &str) -> RowKey {
        use std::fmt::Write;
        let mut candidate = format!("{original}#dup");
        let prefix = candidate.len();
        let mut occupied = |suffix: u64| {
            candidate.truncate(prefix);
            write!(candidate, "{suffix}").unwrap();
            self.index_of(&candidate).is_some()
        };
        let (mut low, mut high) = (0, 1);
        while occupied(high) {
            low = high;
            // A source may itself use every power-of-two suffix. At most
            // u32::MAX keys can exist, so advancing by one here cannot overflow.
            high += if high <= u64::from(u32::MAX) { high } else { 1 };
        }
        while high - low > 1 {
            let mid = (low + high) / 2;
            if occupied(mid) {
                low = mid;
            } else {
                high = mid;
            }
        }
        candidate.truncate(prefix);
        write!(candidate, "{high}").unwrap();
        RowKey::from(candidate)
    }

    #[doc(hidden)]
    pub fn rekey_indexed(
        &mut self,
        rows: &RowSource,
        state: StatesRef<'_>,
        commit: u64,
        offset: Option<f64>,
        skip_anchor_on_reorder: bool,
        mut dropped: impl FnMut(&str),
    ) -> Option<(RowKey, f64)> {
        self.materialize_pending();
        let n = rows.count;
        super::places::assert_row_count_fits_u32(n);
        // If only a fraction of a large list has been visited, stage just those rows
        // and recycle the dense buffers. After a deep scroll or a large shrink, fresh
        // arrays are cheaper and release excess capacity.
        let visited = self.places.indexed_count();
        let recycle = self.lazy_keys
            && self.keys.len() == self.measured.len()
            && n >= self.keys.capacity() / 2
            && n <= self.keys.capacity()
            && visited < n / 4;
        let mut removed = 0;
        let mut drop_key = |key: &str| {
            if removed < 1024 {
                dropped(key);
                removed += 1;
            }
        };
        let mut saved = Vec::new();
        if recycle {
            saved.reserve_exact(visited);
            for old in self.places.indices() {
                let key = &mut self.keys[old];
                if let Some(i) = rows.lookup(state, key) {
                    saved.push((
                        i,
                        key.clone(),
                        self.born[old],
                        self.measured[old],
                        self.row_no_anchor.get(old).copied().unwrap_or(false),
                    ));
                } else {
                    drop_key(key);
                    *key = RowKey::default();
                }
            }
        }
        let mut anchor = if recycle {
            // Only surviving slots still have keys. Resolve against the old geometry.
            offset.and_then(|o| self.first_visible_in_viewport(o, |k| !k.is_empty()))
        } else {
            None
        };
        let (mut keys, mut measured, mut born) = if recycle {
            for i in self.places.indices() {
                self.keys[i] = RowKey::default();
                self.measured[i] = OptExtent::NONE;
            }
            self.born.clear();
            (
                Vec::from(mem::take(&mut self.keys)),
                Vec::from(mem::take(&mut self.measured)),
                Vec::from(mem::take(&mut self.born)),
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        keys = slots(keys, n, RowKey::default());
        measured = slots(measured, n, OptExtent::NONE);
        born = slots(born, n, commit);
        let mut places = Places::with_capacity(visited.min(n));
        let mut flags = if self.row_no_anchor.is_empty() {
            Vec::new()
        } else {
            vec![false; n]
        };
        let mut extents =
            RowExtentIndex::with_gap(n, f64::from(self.estimate), f64::from(self.gap));
        let mut carry = |i: usize, key: RowKey, birth, height: OptExtent, excluded| {
            if i >= n || !keys[i].is_empty() {
                drop_key(&key);
                return;
            }
            keys[i] = key;
            places.insert(&keys, &keys[i], i);
            born[i] = birth;
            if !flags.is_empty() {
                flags[i] = excluded;
            }
            if let Some(h) = height.to_option() {
                measured[i] = height;
                extents.set_extent(i, f64::from(h));
            }
        };
        if recycle {
            for (i, key, birth, height, excluded) in saved {
                carry(i, key, birth, height, excluded);
            }
        } else {
            for old in self.places.indices() {
                let key = &self.keys[old];
                let height = if self.measured.len() == self.keys.len() {
                    self.measured[old]
                } else {
                    OptExtent::NONE
                };
                carry(
                    rows.lookup(state, key).unwrap_or(n),
                    key.clone(),
                    self.born[old],
                    height,
                    self.row_no_anchor.get(old).copied().unwrap_or(false),
                );
            }
            anchor = offset.and_then(|o| {
                self.first_visible_in_viewport(o, |k| places.get(&keys, k).is_some())
            });
        }
        if skip_anchor_on_reorder && removed == 0 {
            anchor = None;
        }
        self.keys_fresh = true;
        self.held = anchor.is_some();
        self.finish_rekey(
            keys,
            places,
            measured,
            Vec::new(),
            Vec::new(),
            flags,
            born,
            extents,
            GridRowMap::build(n, 0, None),
        );
        anchor
    }
}
