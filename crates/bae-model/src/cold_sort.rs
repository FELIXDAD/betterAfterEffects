//! Sorting that is not done per frame.

use std::cmp::Ordering;

/// The stable sorts of a slice for lists of files, menus, reports and the like. The standard
/// ones are compiled anew for each type and each closure, five kilobytes a time; these put
/// numbers in order, by one sort for all, and then the items after them. They are slower for
/// that: what is sorted per frame, or is long, takes the standard ones.
pub trait ColdSort {
    type Item;
    fn cold_sort_by(&mut self, compare: impl FnMut(&Self::Item, &Self::Item) -> Ordering);
    fn cold_sort_by_key<K: Ord>(&mut self, key: impl FnMut(&Self::Item) -> K);
    /// `key` is asked once for each item.
    fn cold_sort_by_cached_key<K: Ord>(&mut self, key: impl FnMut(&Self::Item) -> K);
    fn cold_sort(&mut self)
    where
        Self::Item: Ord;
}

impl<T> ColdSort for [T] {
    type Item = T;

    fn cold_sort_by(&mut self, mut compare: impl FnMut(&T, &T) -> Ordering) {
        let order = sorted(self.len(), &mut |a, b| compare(&self[a], &self[b]));
        arrange(self, order);
    }

    fn cold_sort_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        self.cold_sort_by(|a, b| key(a).cmp(&key(b)));
    }

    fn cold_sort_by_cached_key<K: Ord>(&mut self, key: impl FnMut(&T) -> K) {
        let keys: Vec<K> = self.iter().map(key).collect();
        let order = sorted(self.len(), &mut |a, b| keys[a].cmp(&keys[b]));
        arrange(self, order);
    }

    fn cold_sort(&mut self)
    where
        T: Ord,
    {
        self.cold_sort_by(T::cmp);
    }
}

/// `0..len` by `compare`, equal ones as they were.
fn sorted(len: usize, compare: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    order.sort_by(|&a, &b| compare(a, b));
    order
}

/// Moves item `order[i]` to place `i`, for each.
fn arrange<T>(items: &mut [T], mut order: Vec<usize>) {
    for start in 0..items.len() {
        // Round the ring of places that this one is in.
        let mut at = start;
        loop {
            let from = std::mem::replace(&mut order[at], at);
            if from == start || from == at {
                break;
            }
            items.swap(at, from);
            at = from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sorts_as_the_standard_ones_do() {
        let mut state = 7u64;
        let mut random = move |below: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % below
        };
        for len in (0..40).chain([300]) {
            // (Few different keys: equal ones must stay in their order.)
            let items: Vec<(u64, usize)> = (0..len).map(|i| (random(9), i)).collect();
            let mut want = items.clone();
            want.sort_by_key(|i| i.0);
            let mut by_key = items.clone();
            by_key.cold_sort_by_key(|i| i.0);
            assert_eq!(by_key, want);
            let mut cached = items.clone();
            cached.cold_sort_by_cached_key(|i| i.0.to_string());
            assert_eq!(cached, want);
            let mut by = items.clone();
            by.cold_sort_by(|a, b| b.0.cmp(&a.0));
            want = items.clone();
            want.sort_by_key(|item| std::cmp::Reverse(item.0));
            assert_eq!(by, want);
            let mut texts: Vec<String> = items.iter().map(|i| format!("{i:?}")).collect();
            let mut sorted = texts.clone();
            texts.cold_sort();
            sorted.sort();
            assert_eq!(texts, sorted);
        }
    }
}
