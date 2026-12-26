// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Tables in the order of their keys. The entries lie in one allocation: a table that a project's file fills grows only where
//! memory is found for it, which the maps of the standard library do not offer, and it is written in the order in which it
//! lies.

use std::collections::TryReserveError;

/// Values by their keys, in the order of these.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Table<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<K: Ord, V> Table<K, V> {
    /// The table of these entries, in whatever order they come. That takes less time than to insert one after the other, where
    /// they come in another order than that of their keys.
    ///
    /// # Errors
    ///
    /// Where a key comes more than once, the entries, now in the order of their keys.
    pub fn of(mut entries: Vec<(K, V)>) -> Result<Self, Vec<(K, V)>> {
        if !entries.is_sorted_by(|(a, _), (b, _)| a < b) {
            entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        }
        if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(entries);
        }
        Ok(Self { entries })
    }

    /// The entries in the order of their keys, whose values can be changed.
    pub fn entries_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.entries.iter_mut().map(|(key, value)| (&*key, value))
    }

    /// The place of a key among the entries, or else that where it would come.
    fn find(&self, key: &K) -> Result<usize, usize> {
        self.entries.binary_search_by(|(other, _)| other.cmp(key))
    }

    /// The value of a key.
    #[must_use]
    pub fn get(&self, key: &K) -> Option<&V> {
        self.position(key).map(|at| &self.entries[at].1)
    }

    /// The value of a key, to be changed.
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.position(key).map(|at| &mut self.entries[at].1)
    }

    /// The place of a key's entry, counted from 0.
    #[must_use]
    pub fn position(&self, key: &K) -> Option<usize> {
        self.find(key).ok()
    }

    /// The entry that holds at a place, where each one holds from its key up to the next: before the first one, that holds
    /// too. None where there is no entry.
    #[must_use]
    pub fn holding(&self, place: &K) -> Option<&(K, V)> {
        let after = self.entries.partition_point(|(key, _)| key <= place);
        self.entries.get(after.saturating_sub(1))
    }

    /// Gives a key its value, and returns the one that it had.
    ///
    /// # Errors
    ///
    /// If there is no memory for the entry; the table is as before then.
    pub fn insert(&mut self, key: K, value: V) -> Result<Option<V>, TryReserveError> {
        match self.find(&key) {
            Ok(at) => Ok(Some(std::mem::replace(&mut self.entries[at].1, value))),
            Err(at) => {
                self.entries.try_reserve(1)?;
                self.entries.insert(at, (key, value));
                Ok(None)
            }
        }
    }

    /// Takes a key's entry out.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.position(key).map(|at| self.entries.remove(at).1)
    }

    /// The entries whose keys lie where `after` no longer holds and `within` still does, each of which holds of the first
    /// ones up to some place.
    pub(crate) fn part(&self, before: impl Fn(&K) -> bool, within: impl Fn(&K) -> bool) -> &[(K, V)] {
        let from = self.entries.partition_point(|(key, _)| before(key));
        let rest = &self.entries[from..];
        &rest[..rest.partition_point(|(key, _)| within(key))]
    }
}

impl<K, V> Table<K, V> {
    /// The table without an entry.
    pub const EMPTY: Self = Self { entries: Vec::new() };

    /// How many entries there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries in the order of their keys.
    #[must_use]
    pub fn entries(&self) -> &[(K, V)] {
        &self.entries
    }
}

/// Adds an item to the end of a list where there is memory for it.
pub(crate) fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), TryReserveError> {
    list.try_reserve(1)?;
    list.push(item);
    Ok(())
}

/// A list of so many times the same value.
pub(crate) fn filled<T: Clone>(value: T, count: usize) -> Result<Vec<T>, TryReserveError> {
    let mut list = Vec::new();
    list.try_reserve_exact(count)?;
    list.resize(count, value);
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::Table;

    #[test]
    fn entries_lie_in_the_order_of_their_keys() {
        let mut table = Table::default();
        assert_eq!(table.holding(&1), None);
        for key in [5, 1, 9, 3, 7] {
            assert_eq!(table.insert(key, key * 10), Ok(None));
        }
        assert_eq!(table.insert(3, 0), Ok(Some(30)));
        assert_eq!(table.entries(), [(1, 10), (3, 0), (5, 50), (7, 70), (9, 90)]);
        assert_eq!((table.get(&7), table.get(&8)), (Some(&70), None));
        assert_eq!((table.position(&5), table.position(&6)), (Some(2), None));
        for (place, key) in [(0, 1), (1, 1), (2, 1), (3, 3), (8, 7), (9, 9), (99, 9)] {
            assert_eq!(table.holding(&place).map(|entry| entry.0), Some(key));
        }
        assert_eq!((table.remove(&1), table.remove(&1), table.len()), (Some(10), None, 4));
        if let Some(value) = table.get_mut(&9) {
            *value += 1;
        }
        assert_eq!(table.part(|key| *key < 5, |key| *key < 9), [(5, 50), (7, 70)]);
        assert_eq!(table.part(|key| *key < 10, |_| true), []);
        assert!(!table.is_empty());
    }

    #[test]
    fn a_table_of_entries_in_any_order_has_each_key_once() {
        let table = Table::of(vec![(3, 'c'), (1, 'a'), (2, 'b')]).expect("different keys");
        assert_eq!(table.entries(), [(1, 'a'), (2, 'b'), (3, 'c')]);
        for twice in [vec![(2, 'b'), (1, 'a'), (2, 'c')], vec![(1, 'a'), (1, 'b')]] {
            let count = twice.len();
            assert_eq!(Table::of(twice).map_err(|entries| entries.len()).err(), Some(count));
        }
    }
}
