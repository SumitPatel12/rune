//! Versioned lists with an inverse key function keep dense geometry but sparse identity.
//! Empty slots have never been visited and must be populated before mounting a row.
use super::{GridRowMap, OptExtent, Places, RowExtentIndex, RowKey, VirtualList};
use crate::{el::virtual_rows::RowSource, states::StatesRef};
use std::{ops::Range, rc::Rc};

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
            if self.index_of(key).is_none()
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
            rows.collect_keys_range_into(state, start..i, &mut batch);
            for (slot, mut key) in (start..i).zip(batch.drain(..)) {
                assert!(!key.is_empty(), "virtual_row_index requires nonempty keys");
                if self.index_of(&key).is_some() {
                    let original = key;
                    let mut suffix = 1;
                    loop {
                        key = RowKey::from(format!("{original}#dup{suffix}"));
                        if self.index_of(&key).is_none() {
                            break;
                        }
                        suffix += 1;
                    }
                }
                self.keys[slot] = key;
                self.places.insert(&self.keys, &self.keys[slot], slot);
            }
        }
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
        let mut keys = vec![RowKey::default(); n];
        let mut places = Places::default();
        let mut measured = vec![OptExtent::NONE; n];
        let mut flags = if self.row_no_anchor.is_empty() {
            Vec::new()
        } else {
            vec![false; n]
        };
        let mut born = vec![commit; n];
        let mut extents =
            RowExtentIndex::with_gap(n, f64::from(self.estimate), f64::from(self.gap));
        let mut removed = 0;
        for old in self.places.indices() {
            let key = &self.keys[old];
            let Some(i) = rows.lookup(state, key).filter(|&i| keys[i].is_empty()) else {
                if removed < 1024 {
                    dropped(key);
                    removed += 1;
                }
                continue;
            };
            keys[i] = key.clone();
            places.insert(&keys, key, i);
            born[i] = self.born[old];
            if !flags.is_empty() {
                flags[i] = self.row_no_anchor[old];
            }
            if self.measured.len() == self.keys.len()
                && let Some(height) = self.measured[old].to_option()
            {
                measured[i] = self.measured[old];
                extents.set_extent(i, f64::from(height));
            }
        }
        let anchor = offset
            .filter(|&o| !(skip_anchor_on_reorder && removed == 0) && self.anchors_at(o))
            .and_then(|o| self.first_visible_in_viewport(o, |k| places.get(&keys, k).is_some()));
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
