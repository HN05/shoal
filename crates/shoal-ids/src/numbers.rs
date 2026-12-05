//! The free numbers of a sequence that counts from 1, which every kind of
//! number takes its new ones from.
use std::collections::BTreeSet;

/// The smallest number from 1 that `held` lacks.
pub fn smallest_free(held: impl IntoIterator<Item = u64>) -> u64 {
    let held: BTreeSet<u64> = held.into_iter().collect();
    let mut free = 1;
    for number in held.range(1..) {
        if *number != free {
            break;
        }
        free += 1;
    }
    free
}

#[cfg(test)]
mod tests;
