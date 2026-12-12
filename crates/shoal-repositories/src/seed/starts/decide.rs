//! Whether a new workspace starts from its repository's seed snapshot, from
//! the workspace's seed settings and the snapshot's.
use std::{collections::BTreeSet, fmt};

use crate::seed::build::Settings;

/// A part of the seed settings in which a workspace and the snapshot differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Difference {
    /// The container image, or whether either runs in one.
    Image,
    Build,
    Paths,
    TracksEnv,
    /// The `[env]` keys whose values differ or that only one side sets.
    Env(BTreeSet<String>),
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image => f.write_str("image"),
            Self::Build => f.write_str("build"),
            Self::Paths => f.write_str("output paths"),
            Self::TracksEnv => f.write_str("tracks_env"),
            Self::Env(keys) => {
                let keys: Vec<_> = keys.iter().map(String::as_str).collect();
                write!(f, "[env] {}", keys.join(", "))
            }
        }
    }
}

/// The parts of `snapshot`, the settings the snapshot was built under, that
/// keep a workspace under `workspace` from starting from it; none when it
/// may. `[env]` counts only where the build tool does not track it, since a
/// tool that does rebuilds what the change affects. The image counts by its
/// ID, so a tag pushed again keeps the snapshot away until the seed rebuilds.
pub(crate) fn differences(workspace: &Settings, snapshot: &Settings) -> Vec<Difference> {
    let mut differences = Vec::new();
    if workspace.image != snapshot.image {
        differences.push(Difference::Image);
    }
    if workspace.build != snapshot.build {
        differences.push(Difference::Build);
    }
    if workspace.paths != snapshot.paths {
        differences.push(Difference::Paths);
    }
    if workspace.tracks_env != snapshot.tracks_env {
        differences.push(Difference::TracksEnv);
    } else if !workspace.tracks_env {
        let keys = env_differences(workspace, snapshot);
        if !keys.is_empty() {
            differences.push(Difference::Env(keys));
        }
    }
    differences
}

/// The `[env]` keys in which `workspace` and `snapshot` differ.
fn env_differences(workspace: &Settings, snapshot: &Settings) -> BTreeSet<String> {
    let (ours, theirs) = (&workspace.environment, &snapshot.environment);
    (ours.keys().chain(theirs.keys()))
        .filter(|key| ours.get(*key) != theirs.get(*key))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
