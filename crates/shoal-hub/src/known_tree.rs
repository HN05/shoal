use crate::log;
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::{MemberId, MemberNumber},
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        Member,
        directory::{Directory, Listed, RepositoryOrigin, SpaceSummary},
    },
    list_status::ListStatus,
    model::{HiddenSpaces, RefWorktree},
    space_names::SpaceName,
};
use shoal_store::{Key, State, Write};

use crate::{Hub, daemon::Daemon, time::UnixTime};

shoal_store::stored_record! {
    pub(crate) KnownTree(Known) kind hub_known_tree {
        fn key(_: &Known) -> Key {
            Key::new(TREE)
        }
    }
    schema = crate::SCHEMA;
    writer = KnownTreeWriter;
    samples = tests::trees();
}

const TREE: &str = "tree";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Known {
    machine: MemberId,
    machines: Vec<KnownMachine>,
    spaces: Vec<KnownSpace>,
}

/// The tree keeps a machine's number, so a selector by number names it while the hub cannot be asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct KnownMachine {
    id: MemberId,
    number: MemberNumber,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct KnownSpace {
    #[serde(
        default,
        skip_serializing_if = "shoal_protocol::labels::Labels::is_empty"
    )]
    labels: shoal_protocol::labels::Labels,
    id: SpaceId,
    number: SpaceNumber,
    name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<RefWorktree>,
    repository: Option<RepositoryOrigin>,
    parent: SpaceId,
    machine: MemberId,
    unready: Option<ListStatus>,
}

impl Known {
    fn of(machine: &MemberId, directory: &Directory) -> Self {
        Self {
            machine: machine.clone(),
            machines: (directory.machines.iter())
                .map(|member| KnownMachine {
                    id: member.id.clone(),
                    number: member.number,
                    name: member.name.clone(),
                })
                .collect(),
            // The tree serves lists while the hub cannot be reached, which
            // leave a hidden space out, as they do from the hub's directory.
            spaces: (directory.shown_spaces(HiddenSpaces::Left))
                .map(|listed| KnownSpace {
                    labels: listed.space.labels.clone(),
                    id: listed.space.id.clone(),
                    number: listed.space.number,
                    name: listed.space.name.clone(),
                    worktree: listed.space.worktree.clone(),
                    repository: listed.space.repository.clone(),
                    parent: listed.space.parent.clone(),
                    machine: listed.machine.clone(),
                    unready: (!super::tree::takes_children(listed.space.status))
                        .then_some(listed.space.status),
                })
                .collect(),
        }
    }

    fn directory(self) -> (MemberId, Directory) {
        let machines = (self.machines.into_iter())
            .map(|KnownMachine { id, number, name }| Member {
                number,
                name,
                ..Member::unlisted(id)
            })
            .collect();
        let spaces = (self.spaces.into_iter()).map(listed).collect();
        let directory = Directory {
            machines,
            spaces,
            ..Directory::default()
        };
        (self.machine, directory)
    }
}

fn listed(space: KnownSpace) -> Listed {
    Listed {
        machine: space.machine,
        space: SpaceSummary {
            labels: space.labels,
            id: space.id,
            number: space.number,
            name: space.name,
            worktree: space.worktree,
            repository: space.repository,
            task: None,
            hidden: false,
            parent: space.parent,
            mode: None,
            status: space.unready.unwrap_or(ListStatus::Inactive),
            space_state: None,
            agent: false,
            running: None,
            stoppable: false,
            works: false,
            awaits_activity: false,
            own_agent: false,
            resumable: None,
            permissions: None,
            chat_modes: Vec::new(),
            progress: None,
            threads: Vec::new(),
            approvals: Vec::new(),
            unsent_since: None,
            planning: None,
            items: Vec::new(),
            unfinished: None,
            pooled: false,
            priority: None,
        },
        reported_at: UnixTime::from_seconds(0),
    }
}

impl Hub {
    pub(super) async fn remember_tree(&self, machine: &MemberId, directory: &Directory) {
        let known = Known::of(machine, directory);
        if load(&self.store.state()) == Some(&known) {
            return;
        }
        if let Err(error) = self.store.write(move |tx| store(tx, known)).await {
            log!("hub: could not keep the tree across machines: {error:#}");
        }
    }

    /// While the hub cannot be asked, the tree this machine last learned
    /// stands in, so a removal or restore never takes the other machines'
    /// spaces for none.
    pub(super) async fn directory_or_known(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Option<(MemberId, Directory)>> {
        match self.hub_directory(daemon).await {
            Ok(directory) => Ok(directory),
            Err(error) => {
                let last = self.recall_tree();
                let going_by = match last.is_some() {
                    true => "the tree it last learned",
                    false => "no other machine's spaces",
                };
                log!("hub: going by {going_by}: {error:#}");
                Ok(last)
            }
        }
    }

    pub(super) fn recall_tree(&self) -> Option<(MemberId, Directory)> {
        load(&self.store.state()).cloned().map(Known::directory)
    }
}

fn store(tx: &Write<'_>, known: Known) -> Result<()> {
    tx.put(&KnownTreeWriter::new(), known);
    Ok(())
}

fn load(state: &State) -> Option<&Known> {
    state.get::<KnownTree>(&Key::new(TREE))
}

#[cfg(test)]
mod tests;
