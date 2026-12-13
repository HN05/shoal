//! What a start's arguments alone refuse, before any step reads for it.
use anyhow::Result;
use shoal_protocol::launches::{
    Launch,
    settling::{Dialogue, OpenChoice, PickedSource, Starts},
};

use super::step::Step;
use shoal_core::launches;

/// Refuse what the arguments alone refuse, deciding whether a number names
/// an issue. A creation asks again for the name of the branch it was given
/// in the dialogue where that name is refused.
pub(super) fn settle(launch: &mut Launch, dialogue: &Dialogue) -> Result<Step<()>> {
    match launches::decide_arguments(launch) {
        Ok(target) => {
            launch.target = target;
            Ok(Step::Settled(()))
        }
        Err(error) if typed_branch(launch, dialogue) => Ok(Step::Open(OpenChoice::BranchName {
            refused: Some(format!("{error:#}")),
        })),
        Err(error) => Err(error),
    }
}

/// Whether the launch's branch is the one the caller typed for a new
/// workspace a creation makes.
fn typed_branch(launch: &Launch, dialogue: &Dialogue) -> bool {
    let new_branch = dialogue.source == Some(PickedSource::NewBranch);
    dialogue.starts == Starts::Workspace && new_branch && launch.branch.is_some()
}

#[cfg(test)]
mod tests;
