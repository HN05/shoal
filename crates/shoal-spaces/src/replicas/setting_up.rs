//! Who sets up a worktree wherever its home is.
use anyhow::Result;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::Machine;
use shoal_protocol::model::{WorktreeSelector, WorktreeSetup};
use shoal_protocol::protocol::{Body, Operation, SpaceMethod};

use super::locating::{Elsewhere, Whereabouts};
use crate::{Spaces, daemon::Daemon, scope::Caller};

impl Spaces {
    /// Who sets up the worktree `selector` names: here for one this machine
    /// has, its replica included, else on its home machine.
    pub async fn setup_of(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &WorktreeSelector,
    ) -> Result<WorktreeSetup> {
        let here = match self.locate_worktree(daemon, selector).await? {
            Whereabouts::Here(here)
            | Whereabouts::Elsewhere(Elsewhere {
                replica: Some(here),
                ..
            }) => here,
            Whereabouts::Elsewhere(Elsewhere { worktree, home, .. }) => {
                let worktree = WorktreeSelector::Id(worktree);
                return ask_home_for_setup(daemon, &home, worktree, caller).await;
            }
        };
        let message = format!("you cannot read {}", here.label());
        (daemon.coordination())
            .ensure_worktree(
                daemon.coordination_daemon(),
                caller,
                &here.id,
                Question::Read,
                message,
            )
            .await?;
        self.worktree_setup(&here, Some(&caller.space_id)).await
    }
}

async fn ask_home_for_setup(
    daemon: &dyn Daemon,
    home: &MemberId,
    worktree: WorktreeSelector,
    caller: &Caller,
) -> Result<WorktreeSetup> {
    let home = super::joined_machine(daemon, home).await?;
    let asking = Operation::Space(SpaceMethod::WorktreeSetup { worktree });
    match daemon.relay().ask_machine(&home, asking, caller).await? {
        Body::WorktreeSetup(setup) => Ok(WorktreeSetup {
            machine: Some(Machine::from(&home)),
            ..*setup
        }),
        body => Err(body.unexpected("WorktreeSetup")),
    }
}
