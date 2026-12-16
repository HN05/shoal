use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::time::UnixTime;

/// The number an entry's URLs name. JavaScript clients read it as a
/// number, so it stays below 2^53.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntryId(u64);

impl EntryId {
    const LIMIT: u64 = 1 << 53;

    /// The ID `bits` give, of those a client reads whole.
    pub fn from_bits(bits: u64) -> Self {
        Self(bits % (Self::LIMIT - 1) + 1)
    }

    pub fn parse(text: &str) -> Option<Self> {
        text.parse()
            .ok()
            .filter(|id| (1..Self::LIMIT).contains(id))
            .map(Self)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

/// What a saved or reserved entry is for, and when jobs last used it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Lowercase, as the forge's cache matches keys whatever their case.
    pub key: String,
    pub version: String,
    /// The ref of the job that saved it.
    pub scope: String,
    pub created_at: UnixTime,
    pub used_at: UnixTime,
    /// Whether its upload finished, so jobs may restore it.
    pub complete: bool,
}

/// The entry a job restores for `keys` at `version` from `scopes`: in each
/// scope in turn, for each key in turn, the newest complete entry of that
/// key, else the newest whose key starts with it.
pub fn restored<'a>(
    entries: &'a [(EntryId, Entry)],
    keys: &[String],
    version: &str,
    scopes: &[String],
) -> Option<&'a (EntryId, Entry)> {
    let newest = |scope: &str, matched: &dyn Fn(&Entry) -> bool| {
        (entries.iter())
            .filter(|(_, entry)| entry.complete && entry.version == version && entry.scope == scope)
            .filter(|(_, entry)| matched(entry))
            .max_by_key(|(_, entry)| entry.created_at)
    };
    for scope in scopes {
        for key in keys {
            let found = newest(scope, &|entry| entry.key == *key)
                .or_else(|| newest(scope, &|entry| entry.key.starts_with(key.as_str())));
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

/// How long an upload may go without finishing before eviction takes its
/// entry, which no job then still writes.
pub const ABANDONED_UPLOAD: Duration = Duration::from_secs(60 * 60);

/// The entries eviction deletes, in order: abandoned uploads first, then
/// complete entries, the least recently used first. It never takes an
/// upload that may still go on.
pub fn eviction_order<T>(entries: Vec<(T, Entry)>, now: UnixTime) -> Vec<(T, Entry)> {
    let abandoned = |entry: &Entry| now.duration_since(entry.used_at) >= ABANDONED_UPLOAD;
    let mut evictable: Vec<_> = (entries.into_iter())
        .filter(|(_, entry)| entry.complete || abandoned(entry))
        .collect();
    evictable.sort_by_key(|(_, entry)| (entry.complete, entry.used_at));
    evictable
}

#[cfg(test)]
mod tests;
