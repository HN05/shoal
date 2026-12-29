//! The callers being served, each user's bounded so that none crowds out
//! another.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

const PER_USER: usize = 8;

#[derive(Debug, Clone, Default)]
pub struct Callers(Arc<Mutex<HashMap<u32, usize>>>);

/// A place among a user's callers, free again once dropped.
#[derive(Debug)]
pub struct Place {
    callers: Callers,
    uid: u32,
}

impl Callers {
    pub fn admit(&self, uid: u32) -> Option<Place> {
        let mut served = self.served();
        let count = served.entry(uid).or_default();
        if *count >= PER_USER {
            return None;
        }
        *count += 1;
        Some(Place {
            callers: self.clone(),
            uid,
        })
    }

    pub fn none(&self) -> bool {
        self.served().is_empty()
    }

    fn served(&self) -> MutexGuard<'_, HashMap<u32, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut served = self.callers.served();
        if let Some(count) = served.get_mut(&self.uid) {
            *count -= 1;
            if *count == 0 {
                served.remove(&self.uid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_fills_only_their_own_places() {
        let callers = Callers::default();
        let places: Vec<_> = (0..PER_USER).filter_map(|_| callers.admit(1)).collect();

        assert_eq!(places.len(), PER_USER);
        assert!(callers.admit(1).is_none());
        assert!(callers.admit(2).is_some());

        drop(places);
        assert!(callers.none());
        assert!(callers.admit(1).is_some());
    }
}
