//! What a run's reads show of whether its clients take tokens from its
//! jobserver's fifo. `docs/design/queue.md` says how a key's runs decide,
//! under Concurrency.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FifoUse {
    /// A client took a token.
    Read,
    /// A token waited in the fifo throughout, and no client took one.
    Ignored,
    /// No token waited to be taken, or the run had no jobserver.
    Unknown,
}

impl FifoUse {
    /// What two reads of one step, or two steps merged into one, show
    /// together: a token waited throughout only where it did in both.
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Read, _) | (_, Self::Read) => Self::Read,
            (Self::Ignored, Self::Ignored) => Self::Ignored,
            _ => Self::Unknown,
        }
    }

    /// What a run whose steps show `steps` shows: it read the fifo where
    /// any step did, and ignored it where some step did and none read it.
    pub fn of_run(steps: impl IntoIterator<Item = Self>) -> Self {
        steps
            .into_iter()
            .fold(Self::Unknown, |run, step| match (run, step) {
                (Self::Read, _) | (_, Self::Read) => Self::Read,
                (Self::Ignored, _) | (_, Self::Ignored) => Self::Ignored,
                _ => Self::Unknown,
            })
    }
}

#[cfg(test)]
mod tests;
