//! Hybrid map representation.
//!
//! A Langsam map is stored in one of two forms:
//!
//! - [`Map::Small`]: an ordered vector of `(key, value)` pairs, scanned
//!   linearly. Maps with at most [`INLINE_LIMIT`] distinct entries stay in this
//!   form.
//! - [`Map::Promoted`]: an ordered vector of optional entries (with `None`
//!   marking a tombstone) plus a hash index from key hash to candidate entry
//!   indices. Promotion happens when a 33rd distinct key is inserted and is
//!   permanent; promoted maps are never demoted or compacted.
//!
//! The ordered entry vector is always the source of truth for iteration and
//! printed order. The hash index is a lookup accelerator only; the VM's
//! structural equality resolves any hash collisions.

use std::collections::HashMap;

use crate::value::Value;

/// The largest number of entries a map may hold before it is promoted.
///
/// A map with exactly this many entries remains [`Map::Small`]; inserting one
/// more distinct key promotes it.
pub const INLINE_LIMIT: usize = 32;

/// A Langsam map in either its compact or hash-indexed form.
#[derive(Debug)]
pub enum Map {
    /// A compact, insertion-ordered vector of entries.
    Small(Vec<(Value, Value)>),
    /// A hash-indexed, insertion-ordered vector of entries with tombstones.
    Promoted(PromotedMap),
}

/// The promoted (hash-backed) representation.
///
/// `entries` preserves insertion order and holds `None` for a deleted slot.
/// `index` maps a key hash to the entry indices that share it, so a lookup only
/// inspects the candidates in one bucket before falling back to equality.
#[derive(Debug)]
pub struct PromotedMap {
    /// Entry slots in insertion order; `None` marks a tombstone.
    pub(crate) entries: Vec<Option<(Value, Value)>>,
    /// Key hash to candidate slot indices.
    pub(crate) index: HashMap<u64, Vec<usize>>,
    /// Number of live (non-tombstone) entries.
    pub(crate) live: usize,
}

impl Map {
    /// An empty compact map.
    pub fn empty() -> Self {
        Map::Small(Vec::new())
    }

    /// A compact map holding `entries` verbatim.
    #[allow(dead_code)]
    pub fn from_entries(entries: Vec<(Value, Value)>) -> Self {
        Map::Small(entries)
    }

    /// The number of live entries.
    pub fn len(&self) -> usize {
        match self {
            Map::Small(entries) => entries.len(),
            Map::Promoted(promoted) => promoted.live,
        }
    }

    /// Whether the map has no live entries.
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the map has been promoted to the hash-backed form.
    #[allow(dead_code)]
    pub fn is_promoted(&self) -> bool {
        matches!(self, Map::Promoted(_))
    }

    /// Visit the live entries in insertion order.
    pub fn iter_live(&self) -> LiveEntries<'_> {
        match self {
            Map::Small(entries) => LiveEntries::Small(entries.iter()),
            Map::Promoted(promoted) => {
                LiveEntries::Promoted(promoted.entries.iter().filter_map(Option::as_ref))
            }
        }
    }

    /// The live entries, in insertion order.
    pub fn live_entries(&self) -> Vec<(Value, Value)> {
        self.iter_live().copied().collect()
    }

    /// The value at `index`, if the slot is live.
    pub fn value_at(&self, index: usize) -> Option<Value> {
        match self {
            Map::Small(entries) => entries.get(index).map(|(_, value)| *value),
            Map::Promoted(promoted) => promoted
                .entries
                .get(index)
                .and_then(|slot| slot.as_ref())
                .map(|(_, value)| *value),
        }
    }

    /// The number of tombstone slots (always zero for a compact map).
    #[allow(dead_code)]
    pub fn tombstones(&self) -> usize {
        match self {
            Map::Small(_) => 0,
            Map::Promoted(promoted) => promoted.entries.len() - promoted.live,
        }
    }
}

/// The `filter_map` iterator produced for a promoted map's live entries.
type PromotedEntries<'a> = std::iter::FilterMap<
    std::slice::Iter<'a, Option<(Value, Value)>>,
    fn(&Option<(Value, Value)>) -> Option<&(Value, Value)>,
>;

/// An iterator over a map's live entries, in insertion order.
pub enum LiveEntries<'a> {
    Small(std::slice::Iter<'a, (Value, Value)>),
    Promoted(PromotedEntries<'a>),
}

impl<'a> Iterator for LiveEntries<'a> {
    type Item = &'a (Value, Value);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            LiveEntries::Small(iter) => iter.next(),
            LiveEntries::Promoted(iter) => iter.next(),
        }
    }
}

impl PromotedMap {
    /// Build a promoted map from an ordered list of entries, indexing each one
    /// under `hash_of`. Used by the VM, which knows how to hash a key.
    pub fn from_entries<F>(entries: Vec<(Value, Value)>, mut hash_of: F) -> Self
    where
        F: FnMut(Value) -> u64,
    {
        let mut index: HashMap<u64, Vec<usize>> = HashMap::new();
        let mut slots = Vec::with_capacity(entries.len());
        for (position, (key, value)) in entries.into_iter().enumerate() {
            index.entry(hash_of(key)).or_default().push(position);
            slots.push(Some((key, value)));
        }
        let live = slots.len();
        PromotedMap {
            entries: slots,
            index,
            live,
        }
    }

    /// Append a new entry, indexing it under `hash`.
    pub(crate) fn insert_new(&mut self, hash: u64, key: Value, value: Value) {
        let position = self.entries.len();
        self.entries.push(Some((key, value)));
        self.index.entry(hash).or_default().push(position);
        self.live += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(n: i64) -> Value {
        Value::int(n)
    }

    #[test]
    fn compact_map_counts_live_entries() {
        let map = Map::from_entries(vec![(k(1), k(10)), (k(2), k(20))]);
        assert_eq!(map.len(), 2);
        assert!(!map.is_promoted());
        assert_eq!(map.live_entries(), vec![(k(1), k(10)), (k(2), k(20))]);
        assert_eq!(map.tombstones(), 0);
    }

    #[test]
    fn promoted_map_indexes_and_orders_entries() {
        let map =
            PromotedMap::from_entries(vec![(k(1), k(10)), (k(2), k(20))], |value| match value {
                Value::Int(n) => n as u64,
                _ => 0,
            });
        assert_eq!(map.live, 2);
        assert_eq!(map.index.get(&1), Some(&vec![0]));
        assert_eq!(map.index.get(&2), Some(&vec![1]));
        assert_eq!(map.entries[0], Some((k(1), k(10))));
    }

    #[test]
    fn insert_new_appends_and_shares_buckets() {
        let mut map = PromotedMap {
            entries: Vec::new(),
            index: HashMap::new(),
            live: 0,
        };
        map.insert_new(7, k(1), k(10));
        map.insert_new(7, k(2), k(20));
        assert_eq!(map.live, 2);
        assert_eq!(map.index.get(&7), Some(&vec![0, 1]));
    }
}
