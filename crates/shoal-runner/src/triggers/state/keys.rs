//! Which kept keys of the runs triggers started have outlived their window,
//! and whether a run's key is still live, decided over the kept keys.
use super::records::KeptKey;
use crate::time::UnixTime;

/// The keys of `kept` whose window ended by `now`.
pub fn expired(kept: &[KeptKey], now: UnixTime) -> impl Iterator<Item = &KeptKey> {
    kept.iter().filter(move |key| key.expires_at <= now)
}

/// Whether the trigger `name` of `scope` keeps `key` among `kept` within
/// its window at `now`.
pub fn is_live(kept: &[KeptKey], (scope, name, key): (&str, &str, &str), now: UnixTime) -> bool {
    (kept.iter()).any(|kept| {
        kept.expires_at > now && kept.scope == scope && kept.name == name && kept.key == key
    })
}

#[cfg(test)]
mod tests;
