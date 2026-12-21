use std::{collections::HashSet, fmt};

use crate::seed::build::Build;

/// Best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    SameInputs { changed: usize },
    OtherInputs { changed: usize },
}

impl Fit {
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

/// `fits` go newest first. The same build inputs go before others, then the
/// fewest changed files, and the newest among equals.
pub(crate) fn best(fits: &[Fit]) -> Option<(usize, Fit)> {
    (fits.iter().copied().enumerate()).min_by_key(|(index, fit)| (*fit, *index))
}

#[cfg(test)]
mod tests;
