//! What a joined machine last learned of the other machines' spaces and how
//! they hang together. A removal and a restore go by it while the hub
//! cannot be asked, so a removal never takes a space whose children
//! elsewhere it cannot reach.
use crate::log;
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::OptionalExtension as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::{MemberId, MemberNumber},
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        Member, MemberKind,
        directory::{Directory, Listed, RepositoryOrigin, SpaceSummary},
    },
    list_status::ListStatus,
    model::{HiddenSpaces, RefWorktree, ref_worktree},
    space_names::SpaceName,
};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::{Hub, daemon::Daemon, time::UnixTime};

shoal_store::stored_record! {
    /// The tree of the hub's machines and spaces, as this machine last
    /// learned it.
    KnownTree(Known) in hub_known_tree.tree;
    schema = crate::SCHEMA;
    samples = tests::trees();
}

/// The tree as a machine keeps it: its own ID at the hub, the machines,
/// and every space with the machine it runs on and the space above it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(super) struct Known {
    machine: MemberId,
    machines: Vec<KnownMachine>,
    spaces: Vec<KnownSpace>,
}

/// A machine as the tree keeps it, with its number, so a selector by
/// number names it while the hub cannot be asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct KnownMachine {
    id: MemberId,
    number: MemberNumber,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct KnownSpace {
    id: SpaceId,
    number: SpaceNumber,
    name: SpaceName,
    #[serde(flatten, with = "ref_worktree")]
    #[schemars(with = "ref_worktree::Tagged<RefWorktree>")]
    worktree: Option<RefWorktree>,
    repository: Option<RepositoryOrigin>,
    parent: Option<SpaceId>,
    machine: MemberId,
    /// What it was doing where that keeps it from taking children, as while
    /// it is prepared or removed, else none, so the tree changes only as
    /// that does.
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

    /// The directory this tree holds, as offline machines' spaces it knows
    /// no more of.
    fn directory(self) -> (MemberId, Directory) {
        let machines = (self.machines.into_iter())
            .map(|KnownMachine { id, number, name }| Member {
                id,
                number,
                kind: MemberKind::Machine,
                name,
                version: None,
                joined_at: UnixTime::from_seconds(0),
                last_seen: None,
                connected: false,
                hub: false,
                availability: None,
                capacity: None,
                speeds: Default::default(),
                exclusive: None,
                unreported: None,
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
            items: Vec::new(),
            unfinished: None,
        },
        reported_at: UnixTime::from_seconds(0),
    }
}

impl Hub {
    /// Keep what `directory`, which the hub answered this machine,
    /// `machine`, with, holds of the tree, when it changed.
    pub(super) async fn remember_tree(&self, machine: &MemberId, directory: &Directory) {
        let known = Known::of(machine, directory);
        let changed = {
            let mut last = self.known_tree.lock().unwrap();
            let changed = last.as_ref() != Some(&known);
            *last = Some(known.clone());
            changed
        };
        if !changed {
            return;
        }
        if let Err(error) = self.store.write(move |tx| store(tx, &known)).await {
            log!("hub: could not keep the tree across machines: {error:#}");
        }
    }

    /// This machine's ID at the hub and the hub's directory. While the hub
    /// cannot be asked, the tree this machine last learned stands in for them,
    /// so a removal or restore never takes the other machines' spaces for none.
    /// A machine that never reached the hub knows of none.
    pub(super) async fn directory_or_known(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Option<(MemberId, Directory)>> {
        match self.hub_directory(daemon).await {
            Ok(directory) => Ok(directory),
            Err(error) => {
                let last = self.recall_tree().await?;
                let going_by = match last.is_some() {
                    true => "the tree it last learned",
                    false => "no other machine's spaces",
                };
                log!("hub: going by {going_by}: {error:#}");
                Ok(last)
            }
        }
    }

    /// This machine's ID at the hub and the directory the tree it last
    /// learned holds, if it learned one.
    pub(super) async fn recall_tree(&self) -> Result<Option<(MemberId, Directory)>> {
        let last = self.known_tree.lock().unwrap().clone();
        let known = match last {
            Some(known) => Some(known),
            None => self.store.read(load).await?,
        };
        Ok(known.map(Known::directory))
    }
}

fn store(tx: &Write<'_>, known: &Known) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_known_tree (id, tree) VALUES (1, ?1)
            ON CONFLICT(id) DO UPDATE SET tree=excluded.tree",
        [Json::<KnownTree>::new(known.clone())],
    )?;
    Ok(())
}

fn load(tx: &Connection) -> Result<Option<Known>> {
    let tree = tx
        .query_row("SELECT tree FROM hub_known_tree WHERE id=1", [], |row| {
            row.get::<_, Json<KnownTree>>(0)
        })
        .optional()?;
    Ok(tree.map(Json::into_inner))
}

#[cfg(test)]
mod tests;
