//! Whether a refresh builds a repository's seed, from the build its default
//! branch's tip asks for, the snapshot's and the build that last failed.
use crate::seed::state::{Build, Progress};

/// What a refresh does about the build the tip asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refresh {
    Build,
    /// Nothing, since the snapshot holds that build.
    Current,
    /// Nothing, since that build last failed. It waits for the branch or the
    /// settings to change, or for a daemon restart.
    RepeatsFailure,
}

impl Refresh {
    /// Whether the build that last failed stays remembered. Any other
    /// build, a current one included, makes it worth retrying when it comes
    /// back.
    pub(super) fn keeps_failure(self) -> bool {
        self == Self::RepeatsFailure
    }

    /// Where it finds the seed.
    pub(super) fn progress(self) -> Progress {
        match self {
            Self::Build => Progress::Behind,
            Self::Current => Progress::Current,
            Self::RepeatsFailure => Progress::Failed,
        }
    }
}

/// Where a build leaves the seed: current once it built, behind once
/// protection `stopped` it, since it builds again once it fits, and failed
/// otherwise.
pub(super) fn built(stopped: bool, failed: bool) -> Progress {
    match (stopped, failed) {
        (true, _) => Progress::Behind,
        (false, true) => Progress::Failed,
        (false, false) => Progress::Current,
    }
}

/// What a refresh does about `wanted`, the tip's build, when the snapshot
/// holds `installed` and `failed` last failed.
pub(super) fn refresh(
    wanted: &Build,
    installed: Option<&Build>,
    failed: Option<&Build>,
) -> Refresh {
    if failed == Some(wanted) {
        Refresh::RepeatsFailure
    } else if installed == Some(wanted) {
        Refresh::Current
    } else {
        Refresh::Build
    }
}

#[cfg(test)]
mod tests;
