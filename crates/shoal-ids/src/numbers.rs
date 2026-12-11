use std::collections::BTreeSet;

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
