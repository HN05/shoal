use crate::seed::state::{Build, Progress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refresh {
    Build,
    Current,
    /// It waits for the branch or the settings to change, or for a daemon
    /// restart.
    RepeatsFailure,
}

impl Refresh {
    /// Any other build, a current one included, makes it worth retrying when it
    /// comes back.
    pub(super) fn keeps_failure(self) -> bool {
        self == Self::RepeatsFailure
    }

    pub(super) fn progress(self) -> Progress {
        match self {
            Self::Build => Progress::Behind,
            Self::Current => Progress::Current,
            Self::RepeatsFailure => Progress::Failed,
        }
    }
}

/// Protection's stop leaves it behind, since it builds again once it fits.
pub(super) fn built(stopped: bool, failed: bool) -> Progress {
    match (stopped, failed) {
        (true, _) => Progress::Behind,
        (false, true) => Progress::Failed,
        (false, false) => Progress::Current,
    }
}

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
