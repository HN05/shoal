//! Root's policy: which users the service serves, and what each may use.
use std::{collections::BTreeSet, path::Path};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use crate::trusted_files::{self, Owner};

const MAX_BYTES: u64 = 64 * 1024;

/// The user ID the kernel reports for a peer of a user namespace that maps
/// it to nobody here.
const OVERFLOW: u32 = 65534;

/// `G` is what a user may use of each operation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy<G> {
    #[serde(default = "Vec::new")]
    users: Vec<User<G>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct User<G> {
    uid: u32,
    operations: G,
}

impl<G: for<'de> Deserialize<'de>> Policy<G> {
    pub fn load(path: &Path, owner: Owner) -> Result<Self> {
        let text = trusted_files::read(path, owner, MAX_BYTES)?;
        Self::parse(&text).with_context(|| format!("read the policy {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let policy: Self = toml::from_str(text)?;
        let mut named = BTreeSet::new();
        for User { uid, .. } in &policy.users {
            ensure!(![0, OVERFLOW].contains(uid), "user {uid} cannot be served");
            ensure!(named.insert(uid), "user {uid} has two entries");
        }
        Ok(policy)
    }

    /// What `uid` may use, or `None` for a user root did not name.
    pub fn grants(&self, uid: u32) -> Option<&G> {
        let user = self.users.iter().find(|user| user.uid == uid);
        user.map(|user| &user.operations)
    }
}

#[cfg(test)]
mod tests;
