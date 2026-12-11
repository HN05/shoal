use std::{collections::HashMap, sync::Mutex, time::Duration};

use anyhow::{Result, ensure};
use tokio::time::Instant;

use crate::random;

/// The most steps of one kind the gateway keeps at once, so a flood of
/// sign-ins it never finishes cannot fill its memory.
pub(super) const MOST_KEPT: usize = 4096;

/// The steps of sign-ins under way of one kind, each under a random token,
/// until it is taken or expires.
pub(super) struct Pending<T> {
    lifetime: Duration,
    /// The most steps it keeps at once.
    most: usize,
    kept: Mutex<HashMap<String, (Instant, T)>>,
}

impl<T> Pending<T> {
    pub(super) fn lasting(lifetime: Duration, most: usize) -> Self {
        Self {
            lifetime,
            most,
            kept: Mutex::default(),
        }
    }

    /// Keep `value` under a fresh token, which it returns.
    pub(super) fn keep(&self, value: T) -> Result<String> {
        let token = random::token()?;
        let now = Instant::now();
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|_, (expires, _)| now < *expires);
        ensure!(
            kept.len() < self.most,
            "the gateway has too many sign-ins under way; try again later"
        );
        kept.insert(token.clone(), (now + self.lifetime, value));
        Ok(token)
    }

    /// The value under `token`, once: none for a token it never gave, or
    /// one that was taken or expired.
    pub(super) fn take(&self, token: &str) -> Option<T> {
        let (expires, value) = self.kept.lock().unwrap().remove(token)?;
        (Instant::now() < expires).then_some(value)
    }
}

#[cfg(test)]
mod tests;
