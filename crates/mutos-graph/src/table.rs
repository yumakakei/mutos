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

    /// Exchanges what the table has at each of these keys, which rise, with what is given there: none takes the entry away, and
    /// what was not there is given back as none. This takes a time in proportion to the table at most, however many keys
    /// there are, and for keys that stay or come last to the logarithm of the way from each to the next.
    ///
    /// Made again, it brings back what was there, and for that there always is memory: the table keeps the room that it had.
    ///
    /// # Errors
    ///
    /// If there is no memory for it; the table and what is given are as before then.
    pub fn exchange(&mut self, given: &mut [(K, Option<V>)]) -> Result<(), TryReserveError>
    where
        K: Clone,
    {
        /// So many entries are put into the middle of a table or taken out one by one: each moves all behind it.
        const FEW: usize = 8;
        debug_assert!(given.is_sorted_by(|(a, _), (b, _)| a < b), "keys that do not rise");
        // Those whose keys are there, and those that are not, and where the first of these stands.
        let (mut goes, mut comes, mut first) = (0_usize, 0_usize, self.entries.len());
        let mut from = 0;
        for (key, value) in given.iter() {
            let found = after(&self.entries[from..], key)
                .map(|at| from + at)
                .map_err(|at| from + at);
            let (Ok(at) | Err(at)) = found;
            match (found, value) {
                (Ok(_), None) => (goes, first) = (goes + 1, first.min(at)),
                (Err(_), Some(_)) => (comes, first) = (comes + 1, first.min(at)),
                _ => {}
            }
            from = at;
        }
        // The room for all that is there and all that comes, though some may go: with as much, all can go back as well.
        let room = self.entries.capacity().max(self.entries.len().saturating_add(comes));
        let mut all = Vec::new();
        let is_few = goes + comes <= FEW || first == self.entries.len();
        if !is_few && all.try_reserve_exact(room).is_ok() {
            self.merge(given, all);
            return Ok(());
        }
        self.entries.try_reserve(comes)?;
        // From the last key on, as what stands before it stays in its order.
        let mut ordered = self.entries.len();
        for (key, value) in given.iter_mut().rev() {
            let found = before(&self.entries[..ordered], key);
            match (found, &mut *value) {
                (Ok(at), Some(value)) => std::mem::swap(value, &mut self.entries[at].1),
                (Ok(at), None) if is_few => *value = Some(self.entries.remove(at).1),
                (Ok(at), None) => *value = Some(self.entries.swap_remove(at).1),
                (Err(at), Some(_)) => {
                    let at = if is_few { at } else { self.entries.len() };
                    if let Some(value) = value.take() {
                        self.entries.insert(at, (key.clone(), value));
                    }
                }
                (Err(_), None) => {}
            }
            let (Ok(at) | Err(at)) = found;
            ordered = at;
        }
        if !is_few {
            self.entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        }
        Ok(())
    }

    /// The same in one pass, with the entries in another list, which has room for all.
    fn merge(&mut self, given: &mut [(K, Option<V>)], mut all: Vec<(K, V)>)
    where
        K: Clone,
    {
        let mut given = given.iter_mut().peekable();
        for (key, mut value) in std::mem::take(&mut self.entries) {
            while let Some((new, value)) = given.next_if(|(new, _)| *new < key) {
                all.extend(value.take().map(|value| (new.clone(), value)));
            }
            match given.next_if(|(new, _)| *new == key) {
                Some((_, new @ None)) => {
                    *new = Some(value);
                    continue;
                }
                Some((_, Some(new))) => std::mem::swap(new, &mut value),
                None => {}
            }
            all.push((key, value));
        }
        for (new, value) in given {
            all.extend(value.take().map(|value| (new.clone(), value)));
        }
        self.entries = all;
    }

    /// Takes a key's entry out.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.position(key).map(|at| self.entries.remove(at).1)
    }

    /// The table of those entries of which `copy` makes a copy.
    pub(crate) fn copied(
        &self,
        mut copy: impl FnMut(&K, &V) -> Result<Option<V>, TryReserveError>,
    ) -> Result<Self, TryReserveError>
    where
        K: Clone,
    {
        let mut entries = Vec::new();
        entries.try_reserve_exact(self.entries.len())?;
        for (key, value) in &self.entries {
            if let Some(value) = copy(key, value)? {
                entries.push((key.clone(), value));
            }
        }
        Ok(Self { entries })
    }

    /// The entries whose keys lie where `after` no longer holds and `within` still does, each of which holds of the first
    /// ones up to some place.
    pub(crate) fn part(&self, before: impl Fn(&K) -> bool, within: impl Fn(&K) -> bool) -> &[(K, V)] {
        let from = self.entries.partition_point(|(key, _)| before(key));
        let rest = &self.entries[from..];
        &rest[..rest.partition_point(|(key, _)| within(key))]
    }
}

/// Where a key stands among entries whose keys rise, or where it would, found from the first one on: by steps that double,
/// and then by halves. So keys that follow one another are found in a time in proportion to the logarithm of the way from each
/// to the next.
fn after<K: Ord, V>(entries: &[(K, V)], key: &K) -> Result<usize, usize> {
    let (mut passed, mut step) = (0, 1);
    while passed + step <= entries.len() && entries[passed + step - 1].0 < *key {
        (passed, step) = (passed + step, 2 * step);
    }
    let end = entries.len().min(passed + step);
    let found = entries[passed..end].binary_search_by(|(own, _)| own.cmp(key));
    found.map(|at| passed + at).map_err(|at| passed + at)
}

/// The same, from the last one back.
fn before<K: Ord, V>(entries: &[(K, V)], key: &K) -> Result<usize, usize> {
    let (mut left, mut step) = (entries.len(), 1);
    while step <= left && entries[left - step].0 > *key {
        (left, step) = (left - step, 2 * step);
    }
    let start = left.saturating_sub(step);
    let found = entries[start..left].binary_search_by(|(own, _)| own.cmp(key));
    found.map(|at| start + at).map_err(|at| start + at)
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

    /// The entries themselves, in this order.
    #[must_use]
    pub fn into_entries(self) -> Vec<(K, V)> {
        self.entries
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
    use super::{Table, after, before};

    #[test]
    fn a_key_is_found_from_either_end() {
        for length in 0..70 {
            let entries: Vec<(u32, ())> = (0..length).map(|k| (2 * k + 1, ())).collect();
            for key in 0..2 * length + 3 {
                let found = entries.binary_search_by(|(own, ())| own.cmp(&key));
                assert_eq!(
                    (after(&entries, &key), before(&entries, &key)),
                    (found, found),
                    "{key} in {length}"
                );
            }
        }
    }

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
    fn many_entries_are_exchanged_as_one_by_one() {
        // Tables of up to 24 of 40 keys, and any of these exchanged, by the bits of numbers that are drawn.
        let mut state = 1_u64;
        let mut draw = || {
            state = state
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            state ^ (state >> 32)
        };
        for _ in 0..4_000 {
            let (own, keys, values) = (draw() & draw(), draw() & draw(), draw());
            let of = |bits: u64| (0..40_u32).filter(move |key| bits >> key & 1 == 1);
            let table = || Table::of(of(own).map(|key| (key, key * 10)).collect()).expect("different keys");
            let mut given: Vec<(u32, Option<u32>)> = of(keys)
                .map(|key| (key, (values >> key & 1 == 1).then_some(key * 10 + 1)))
                .collect();
            let (mut at_once, mut one_by_one) = (table(), table());
            let mut expected = given.clone();
            for (key, value) in &mut expected {
                *value = match value.take() {
                    Some(value) => one_by_one.insert(*key, value).expect("memory"),
                    None => one_by_one.remove(key),
                };
            }
            at_once.exchange(&mut given).expect("memory");
            assert_eq!((&at_once, &given), (&one_by_one, &expected));
            // Once more, and all is as it was.
            at_once.exchange(&mut given).expect("memory");
            assert_eq!(at_once, table());
        }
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
