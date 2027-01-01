//! The work in progress that a daemon exit would cut off, named for the
//! client that asked for the exit.
use anyhow::Result;
use shoal_store::Read;

use crate::daemon::Manager;
use crate::protocol::{Work, WorkPlace};
use crate::state::WorkspaceState;
use shoal_ids::space_ids::SpaceId;
use shoal_spaces::workspace::preparation_waits;

impl Manager {
    /// Each workspace in a state an exit would interrupt, except one whose
    /// preparation has not started and waits for the next daemon too, each
    /// operation and connected command that would stop in a workspace not
    /// already listed, or, when none, the requests and background passes that
    /// keep the daemon from exiting.
    pub(crate) async fn work_an_exit_cuts_off(&self) -> Result<Vec<Work>> {
        let workspaces = self.store.read(workspaces).await?;
        let mut work: Vec<_> = (workspaces.iter())
            .filter(|recorded| recorded.interrupted())
            .map(|recorded| Work::Workspace {
                workspace: recorded.place.clone(),
                state: recorded.state,
            })
            .collect();
        let operations = (self.operations.running().into_iter())
            .map(|entry| (entry.workspace.clone(), Some(entry.kind)));
        let commands =
            (self.agents.spaces_an_exit_cuts_off().await?.into_iter()).map(|id| (id, None));
        for (id, operation) in operations.chain(commands) {
            if work.iter().any(|listed| working_in(listed) == Some(&id)) {
                continue;
            }
            let Some(recorded) = workspaces.iter().find(|recorded| recorded.place.id == id) else {
                continue;
            };
            let workspace = recorded.place.clone();
            work.push(match operation {
                Some(operation) => Work::Operation {
                    workspace,
                    operation,
                },
                None => Work::Command { workspace },
            });
        }
        if work.is_empty() {
            work.push(Work::Other);
        }
        Ok(work)
    }
}

/// The workspace `work` works in.
fn working_in(work: &Work) -> Option<&SpaceId> {
    match work {
        Work::Workspace { workspace, .. }
        | Work::Operation { workspace, .. }
        | Work::Command { workspace } => Some(&workspace.id),
        Work::Other => None,
    }
}

struct Recorded {
    place: WorkPlace,
    state: WorkspaceState,
    preparation_waits: bool,
}

impl Recorded {
    fn interrupted(&self) -> bool {
        !self.preparation_waits
            && WorkspaceState::transient().any(|transient| transient == self.state)
    }
}

/// Every workspace, by number.
fn workspaces(tx: &Read<'_>) -> Result<Vec<Recorded>> {
    let state = tx.state();
    let mut workspaces: Vec<_> = (shoal_store::spaces::all_facts(state).into_iter())
        .filter_map(|space| {
            Some(Recorded {
                state: space.state?,
                preparation_waits: preparation_waits(state, &space.id).is_some(),
                place: WorkPlace {
                    id: space.id,
                    number: space.number,
                    name: space.name.into(),
                },
            })
        })
        .collect();
    workspaces.sort_by_key(|recorded| recorded.place.number);
    Ok(workspaces)
}
