use std::{collections::BTreeSet, fmt};

use crate::seed::build::Settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Difference {
    /// The container image, or whether either runs in one.
    Image,
    Build,
    Paths,
    TracksEnv,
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

/// `[env]` counts only where the build tool does not track it, since a tool
/// that does rebuilds what the change affects. The image counts by its ID,
/// so a tag pushed again keeps the snapshot away until the seed rebuilds.
pub(crate) fn differences(workspace: &Settings, snapshot: &Settings) -> Vec<Difference> {
    let mut differences = Vec::new();
    if workspace.image != snapshot.image {
        differences.push(Difference::Image);
    }
    if workspace.build != snapshot.build {
        differences.push(Difference::Build);
    }
    if workspace.outputs != snapshot.outputs {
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

fn env_differences(workspace: &Settings, snapshot: &Settings) -> BTreeSet<String> {
    let (ours, theirs) = (&workspace.environment, &snapshot.environment);
    (ours.keys().chain(theirs.keys()))
        .filter(|key| ours.get(*key) != theirs.get(*key))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
