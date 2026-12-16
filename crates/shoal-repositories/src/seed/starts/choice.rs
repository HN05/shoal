//! Which of a seed's snapshots a new worktree starts from, from the files
//! each snapshot's commit differs in from the worktree's.
use std::{collections::HashSet, fmt};

use crate::seed::build::Build;

/// How well a snapshot fits a worktree, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    /// Its commit has the worktree's build inputs, and differs in `changed`
    /// other files.
    SameInputs { changed: usize },
    /// Its commit differs from the worktree's in build inputs, and in
    /// `changed` files in all.
    OtherInputs { changed: usize },
}

impl Fit {
    /// How `build`'s snapshot fits a worktree whose commit differs from
    /// the snapshot's in the files `changed`.
    pub(crate) fn of(build: &Build, changed: &HashSet<String>) -> Self {
        let count = changed.len();
        match changed.iter().any(|file| build.reads_input(file)) {
            false => Self::SameInputs { changed: count },
            true => Self::OtherInputs { changed: count },
        }
    }
}

impl fmt::Display for Fit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SameInputs { changed } => {
                write!(f, "same build inputs, {changed} other files changed")
            }
            Self::OtherInputs { changed } => {
                write!(
                    f,
                    "no snapshot has its build inputs, {changed} files changed"
                )
            }
        }
    }
}

/// The index of the best of `fits`, which go newest first, with its fit:
/// the same build inputs before others, then the fewest changed files, and
/// the newest among equals.
pub(crate) fn best(fits: &[Fit]) -> Option<(usize, Fit)> {
    (fits.iter().copied().enumerate()).min_by_key(|(index, fit)| (*fit, *index))
}

#[cfg(test)]
mod tests;
