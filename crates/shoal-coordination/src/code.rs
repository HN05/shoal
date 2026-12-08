//! The places in code that posts and changes point at, followed as the
//! code changes.
use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::code::kept_text;

mod following;
mod recording;
pub(crate) mod records;
mod versions;

pub use following::Followed;
pub(crate) use recording::NewCode;
pub use recording::{canonical, relative};
pub(crate) use records::CodeKind;

/// The spaces whose versions `code` keeps, by repository.
pub(crate) fn versioned(code: &[NewCode]) -> BTreeMap<RepositoryId, BTreeSet<SpaceId>> {
    let mut versioned: BTreeMap<RepositoryId, BTreeSet<SpaceId>> = BTreeMap::new();
    for code in code {
        (versioned.entry(code.repository_id.clone()).or_default()).insert(code.space_id.clone());
    }
    versioned
}

#[cfg(test)]
mod tests;
