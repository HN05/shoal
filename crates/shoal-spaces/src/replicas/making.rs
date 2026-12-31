//! The replica machine's side: it asks the home for the worktree and makes
//! its replica from what the home sends.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{AskedReplica, ReplicaSnapshot, SentReplica, WorktreeHold};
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

/// How this machine took a replica the home answered for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Took {
    /// The space has its access to the new replica.
    Made,
    /// This machine had it, so the space still gets its access.
    Held,
}

/// What a home answered, while no other space here asks it.
pub(crate) struct Answered {
    pub(crate) home: MemberId,
    pub(crate) sent: SentReplica,
    _making: tokio::sync::OwnedMutexGuard<()>,
}

pub(super) struct Taken {
    pub(super) worktree: WorktreeId,
    /// The access the home lets the space have.
    pub(super) access: Access,
    pub(super) took: Took,
}

impl Spaces {
    /// Gives `reader` read access to this machine's replica of the worktree
    /// of `target`, which runs on `home`, made now if this machine has none.
    pub(crate) async fn read_replica(
        &self,
        daemon: &Arc<dyn Daemon>,
        reader: &SpaceId,
        (target, home): (&SpaceSelector, &Member),
        caller: &Caller,
    ) -> Result<WorktreeId> {
        let asked = AskedReplica::OfSpace(target.clone());
        let taken = (self.take_replica(daemon, reader, home, (asked, None), caller)).await?;
        if taken.took == Took::Held {
            self.read_held_replica(reader, &taken.worktree).await?;
        }
        Ok(taken.worktree)
    }

    /// Asks the machine `home` for the worktree `asked` names. Spaces take one
    /// home's replicas one at a time, so one that asks while another makes
    /// the same replica tells the home it holds it.
    pub(crate) async fn ask_home(
        &self,
        daemon: &dyn Daemon,
        home: &Member,
        asked: AskedReplica,
        caller: &Caller,
    ) -> Result<Answered> {
        let making = self.making_replicas.from(&home.id).lock_owned().await;
        let sent = self.ask_for_replica(daemon, asked, home, caller).await?;
        Ok(Answered {
            home: home.id.clone(),
            sent,
            _making: making,
        })
    }

    /// Records the replica the home `answered` with, which `space` has the
    /// answer's access to and holds as `hold` says. Its worktree is still to
    /// be made and set up.
    pub(crate) async fn record_replica(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        hold: Option<WorktreeHold>,
        (home, worktree, access): (&MemberId, &WorktreeId, Access),
        snapshot: &ReplicaSnapshot,
    ) -> Result<()> {
        let replica = records::StoredReplica {
            worktree_id: worktree.clone(),
            home: home.clone(),
            head: snapshot.head.clone(),
            branch: snapshot.branch.clone(),
            files: snapshot.files.clone(),
            synced: Some(snapshot.synced),
            home_gone: None,
        };
        let holder = Holder {
            space: space.clone(),
            access,
            hold,
            builds_on: None,
            replica: Some(replica),
        };
        (self.create_replica(daemon, holder, (worktree, snapshot))).await?;
        self.syncing.want(worktree);
        Ok(())
    }

    /// This machine's replica of the worktree `asked` names, whose home is
    /// `home`. One made now comes with the access `space` asked for and the
    /// hold on it.
    pub(super) async fn take_replica(
        &self,
        daemon: &Arc<dyn Daemon>,
        space: &SpaceId,
        home: &Member,
        (asked, hold): (AskedReplica, Option<WorktreeHold>),
        caller: &Caller,
    ) -> Result<Taken> {
        let answered = self.ask_home(&**daemon, home, asked, caller).await?;
        let SentReplica {
            worktree,
            access,
            snapshot,
        } = &answered.sent;
        let took = match snapshot {
            None => Took::Held,
            Some(snapshot) => {
                let replica = (&answered.home, worktree, *access);
                self.record_replica(&**daemon, space, hold, replica, snapshot)
                    .await?;
                (self.set_up_replica(daemon, space, worktree.clone(), caller)).await?;
                Took::Made
            }
        };
        let (worktree, access) = (worktree.clone(), *access);
        Ok(Taken {
            worktree,
            access,
            took,
        })
    }

    async fn ask_for_replica(
        &self,
        daemon: &dyn Daemon,
        asked: AskedReplica,
        home: &Member,
        caller: &Caller,
    ) -> Result<SentReplica> {
        let this = (daemon.machines().this_machine().await?)
            .context("this machine is in no hub, so it makes no replicas")?;
        let held = records::replicas_of(&self.store.state(), &home.id);
        let asked = SpaceMethod::SendReplica {
            asked,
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

    async fn create_replica(
        &self,
        daemon: &dyn Daemon,
        holder: Holder,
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
            held_by: Some(holder),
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
        space: &SpaceId,
        worktree: WorktreeId,
        caller: &Caller,
    ) -> Result<()> {
        let setup = Preparation {
            setup: true,
            post_setup: true,
            ..Preparation::default()
        };
        let holder = SpaceSelector::id(space);
        let workspace = self.workspace_at(&holder, Some(&worktree)).await?;
        let prepared = (&workspace, Some(worktree));
        (self.start_preparation(daemon, prepared, setup, None, caller)).await?;
        Ok(())
    }
}
