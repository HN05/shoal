//! Which waiting work may take the exclusive caches it needs. Work takes all
//! of them as it is admitted, or none.
use std::collections::HashSet;

/// What work does where another holds an exclusive cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenBusy {
    /// It waits for the holder to release the cache.
    Wait,
    /// It works in an empty directory of its own.
    Temporary,
}

/// An exclusive cache that waiting work needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need<C> {
    pub cache: C,
    pub when_busy: WhenBusy,
}

/// The caches that keep work waiting, those it needs that are held or that
/// work ahead of it takes first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked<C>(pub Vec<C>);

/// For each of `waiting`, in rank order, whether it may take its caches beside
/// the ones `held`. Work ahead keeps its place: what it waits for goes to no
/// work behind it, which could otherwise keep one of its caches busy forever.
/// Leave out work that something else holds back, so that a cache it cannot
/// use yet stays free for others.
pub fn eligible<C: Clone + Eq + std::hash::Hash>(
    held: &HashSet<C>,
    waiting: &[Vec<Need<C>>],
) -> Vec<Result<(), Blocked<C>>> {
    let mut taken = held.clone();
    let mut decided = Vec::with_capacity(waiting.len());
    for needs in waiting {
        let awaited = (needs.iter()).filter(|need| need.when_busy == WhenBusy::Wait);
        let caches: Vec<C> = awaited.map(|need| need.cache.clone()).collect();
        let busy: Vec<C> = (caches.iter())
            .filter(|cache| taken.contains(*cache))
            .cloned()
            .collect();
        taken.extend(caches);
        decided.push(match busy.is_empty() {
            true => Ok(()),
            false => Err(Blocked(busy)),
        });
    }
    decided
}

/// Where admitted work finds a cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granted {
    /// In the cache's one directory, which it holds until it ends.
    Held,
    Temporary,
}

/// What work with `needs` is granted for each as it is admitted beside the
/// caches `held`. None where it must wait, and then it takes nothing.
pub fn grant<C: Eq + std::hash::Hash>(
    held: &HashSet<C>,
    needs: &[Need<C>],
) -> Option<Vec<Granted>> {
    (needs.iter())
        .map(|need| match (held.contains(&need.cache), need.when_busy) {
            (false, _) => Some(Granted::Held),
            (true, WhenBusy::Temporary) => Some(Granted::Temporary),
            (true, WhenBusy::Wait) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
