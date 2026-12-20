//! What an unmerge's worker and the daemon exchange: the worker asks, and
//! the daemon takes the step. `docs/design/git.md` (Unmerge) describes the
//! steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnmergeStepped {
    /// The unmerge stands at its next step, which the worker asks for.
    GoesOn,
    /// The unmerge ended, and its operation reports how.
    Ended,
}
