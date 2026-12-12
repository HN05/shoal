use super::{Verdict, ready, workspace};
use crate::model::{HoldPlacer, Space};
use crate::space_state::Claim;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    Workspace,
    Chat,
    Agent,
}

pub fn require_available(name: &str, converting: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        !converting,
        "{name} is converting already; its agent restarts in the new place once its turn ends"
    );
    Ok(())
}

impl Conversion {
    pub fn judge(self, space: &Space) -> Verdict {
        if let Err(error) = require_available(
            &space.name,
            space.space_state.retention.contains(&Claim::Converting),
        ) {
            return Verdict::Refused(super::StateReason::Converting, error);
        }
        match self {
            Self::Agent => Verdict::Accepted,
            Self::Workspace if space.worktree().is_some() => Verdict::Lacking(Some(
                anyhow::anyhow!("{} is a workspace already", space.name),
            )),
            Self::Workspace if space.repository_id().is_none() => Verdict::Refused(
                super::StateReason::NoRepository,
                anyhow::anyhow!(
                    "chat {} has no repository to make a workspace in",
                    space.name
                ),
            ),
            Self::Workspace => Verdict::Accepted,
            Self::Chat => workspace(space, |tree| {
                if let refusal @ Verdict::Refused(..) = ready(space, tree.state) {
                    return refusal;
                }
                if space
                    .holds
                    .iter()
                    .any(|hold| hold.placed_by == HoldPlacer::User)
                {
                    return Verdict::Refused(
                        super::StateReason::UserHold,
                        anyhow::anyhow!(
                            "the user holds workspace {}; release the hold first",
                            space.name
                        ),
                    );
                }
                if let Some(stacked) = tree.stacked_worktrees.first() {
                    return Verdict::Refused(
                        super::StateReason::Stacked,
                        anyhow::anyhow!(
                            "worktree {} builds on the branch of {}; it keeps its worktree while another builds on it",
                            stacked.described(),
                            space.name
                        ),
                    );
                }
                Verdict::Accepted
            }),
        }
    }
}
