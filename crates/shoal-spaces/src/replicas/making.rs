//! The replica machine's side: it asks the home for the worktree and makes
//! its replica from what the home sends.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{ReplicaSnapshot, SentReplica};
use shoal_protocol::protocol::operations::Preparation;
use shoal_protocol::protocol::{Body, CommitStart, CreationOptions, Operation, SpaceMethod};
use shoal_protocol::space_names::SpaceSelector;

use super::{WorktreeCopy, records};
use crate::workspace::{Holder, NewWorkspace};
use crate::worktree_numbers::Identity;
use crate::{Spaces, daemon::Daemon, model::Access, scope::Caller};

/// One lock for each home, which readers hold while they make its replicas.
#[derive(Default)]
pub(crate) struct Making(Mutex<HashMap<MemberId, Arc<tokio::sync::Mutex<()>>>>);

impl Making {
    fn from(&self, home: &MemberId) -> Arc<tokio::sync::Mutex<()>> {
        let mut homes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        homes.entry(home.clone()).or_default().clone()
    }
}

impl Spaces {
    /// Gives `reader` read access to this machine's replica of the worktree
    /// of `target`, which runs on `home`, made now if this machine has none.
    /// Readers make one home's replicas one at a time, so one that asks while
    /// another makes the same replica tells the home it holds it.
    pub(crate) async fn read_replica(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        (target, home): (&SpaceSelector, &Member),
        caller: &Caller,
    ) -> Result<WorktreeId> {
        let making = self.making_replicas.from(&home.id);
        let _making = making.lock().await;
        let sent = self
            .ask_for_replica(&**daemon, target, home, caller)
            .await?;
        let SentReplica { worktree, snapshot } = sent;
        match snapshot {
            None => self.read_held_replica(reader, &worktree).await?,
            Some(snapshot) => {
                let made = (worktree.clone(), snapshot);
                self.make_replica(daemon, reader, home, made, caller)
                    .await?;
            }
        }
        Ok(worktree)
    }

    async fn ask_for_replica(
        &self,
        daemon: &dyn Daemon,
        target: &SpaceSelector,
        home: &Member,
        caller: &Caller,
    ) -> Result<SentReplica> {
        let this = (daemon.machines().this_machine().await?)
            .context("this machine is in no hub, so it makes no replicas")?;
        let held = records::replicas_of(&self.store.state(), &home.id);
        let asked = SpaceMethod::SendReplica {
            space: target.clone(),
            to: this.id,
            held,
        };
        let asking = Operation::Space(asked);
        match daemon.relay().ask_machine(home, asking, caller).await? {
            Body::SentReplica(sent) => Ok(*sent),
            body => Err(body.unexpected("SentReplica")),
        }
    }

    async fn read_held_replica(&self, reader: &SpaceId, worktree: &WorktreeId) -> Result<()> {
        let (reader, worktree) = (reader.clone(), worktree.clone());
        self.store
            .write(move |tx| {
                let copy = records::copy_of(&tx.state(), &worktree);
                ensure!(
                    copy == WorktreeCopy::Replica,
                    "the replica of worktree {worktree} went while its home sent it"
                );
                if !crate::accesses::records::grant_read(tx, &reader, &worktree) {
                    bail!("this space writes the replica of worktree {worktree} already");
                }
                Ok(())
            })
            .await
    }

    /// The reader holds the replica it makes, which goes with the last
    /// space with access to it. Its setup runs once it is made.
    async fn make_replica(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        home: &Member,
        (worktree, snapshot): (WorktreeId, ReplicaSnapshot),
        caller: &Caller,
    ) -> Result<()> {
        (self.create_replica(&**daemon, reader, home, (&worktree, &snapshot))).await?;
        self.set_up_replica(daemon, reader, worktree, caller).await
    }

    async fn create_replica(
        &self,
        daemon: &dyn Daemon,
        reader: &SpaceId,
        home: &Member,
        (worktree, snapshot): (&WorktreeId, &ReplicaSnapshot),
    ) -> Result<()> {
        let repository = (daemon.repositories())
            .register_repository(snapshot.origin.clone().into(), None, None)
            .await?;
        let new = NewWorkspace {
            worktree: Some(Identity {
                id: worktree.clone(),
                number: Some(snapshot.number),
            }),
            files: Some(snapshot.files.clone()),
            held_by: Some(Holder {
                space: reader.clone(),
                access: Access::Read,
                builds_on: None,
                replica: Some(records::StoredReplica {
                    worktree_id: worktree.clone(),
                    home: home.id.clone(),
                    head: snapshot.head.clone(),
                    branch: snapshot.branch.clone(),
                    files: snapshot.files.clone(),
                }),
            }),
            pending: true,
            options: CreationOptions {
                name: Some(snapshot.name.clone()),
                ..CreationOptions::default()
            },
            ..NewWorkspace::default()
        };
        let start = CommitStart::Revision(Some(snapshot.head.to_string()));
        let selector = crate::repository::Selector::from(&repository.id);
        let created = (self.create_at_commit_start(daemon, selector, start, new)).await;
        // The pending worktree keeps the commits it starts from.
        let carried = (snapshot.origin.as_str(), &snapshot.files);
        self.release_carried_hold(daemon, carried).await;
        created.map(drop)
    }

    async fn set_up_replica(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        worktree: WorktreeId,
        caller: &Caller,
    ) -> Result<()> {
        let setup = Preparation {
            setup: true,
            post_setup: true,
            ..Preparation::default()
        };
        let holder = SpaceSelector::id(reader);
        let workspace = self.workspace_at(&holder, Some(&worktree)).await?;
        let prepared = (&workspace, Some(worktree));
        (self.start_preparation(daemon, prepared, setup, None, caller)).await?;
        Ok(())
    }
}
