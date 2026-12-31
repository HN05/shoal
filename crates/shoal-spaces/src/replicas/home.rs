//! The home's side: what it sends a machine that makes a replica of one of
//! its worktrees.
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::{Question, worktrees::Decision};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{Access, AskedAccess, AskedReplica, ReplicaSnapshot, SentReplica};

use super::{Sent, WorktreeCopy, records};
use crate::{Spaces, daemon::Daemon, model::Workspace, scope::Caller};

impl Spaces {
    /// Decides what access the caller may give to the worktree `asked` names,
    /// but for that of a space, which the caller is known to read. `held` is
    /// what `to` has of this machine's worktrees, which the home lists for it
    /// from then on.
    pub async fn send_replica(
        &self,
        daemon: &dyn Daemon,
        asked: &AskedReplica,
        (to, held): (&MemberId, &[WorktreeId]),
        caller: &Caller,
    ) -> Result<SentReplica> {
        let (workspace, access) = match asked {
            AskedReplica::OfSpace(space) => {
                (self.readable_worktree(daemon, space).await?, Access::Read)
            }
            AskedReplica::OfWorktree { worktree, access } => {
                let given = self.given_from_home(daemon, caller, worktree, *access);
                let given = given.await?;
                (self.readable_by_id(daemon, worktree).await?, given)
            }
        };
        let worktree = workspace.repository.worktree.id.clone();
        ensure!(
            records::copy_of(&self.store.state(), &worktree) == WorktreeCopy::Home,
            "the worktree of {} is a replica; ask its home machine for one",
            workspace.name
        );
        let machine = joined_machine(daemon, to).await?;
        let snapshot = match super::sent(&worktree, held) {
            Sent::Held => None,
            Sent::Snapshot => {
                Some((self.replica_snapshot(daemon, &workspace, &machine, caller)).await?)
            }
        };
        self.list_replicas_on(to, held, &worktree).await?;
        // So the home watches the worktree from now on.
        self.syncing.want(&worktree);
        // The hub takes a replica whose home it does not list for one whose
        // home lost the worktree.
        ensure!(
            snapshot.is_none() || daemon.hub().reported_now().await,
            "the hub has not listed worktree w{number} yet, so another machine makes no replica of it",
            number = workspace.repository.worktree.number
        );
        Ok(SentReplica {
            worktree,
            access,
            snapshot,
        })
    }

    /// The access to this machine's `worktree` that `caller` may give a
    /// space, as it `asked`.
    async fn given_from_home(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        worktree: &WorktreeId,
        asked: AskedAccess,
    ) -> Result<Access> {
        let (coordination, reach) = (daemon.coordination(), daemon.coordination_daemon());
        let (access, question) = match asked {
            AskedAccess::Exactly { access, hold } => (access, super::access::needed(access, hold)),
            AskedAccess::Widest => {
                let controls =
                    coordination.worktree_decision(reach, caller, worktree, Question::Control);
                match controls.await? {
                    Decision::Yes => return Ok(Access::Write),
                    Decision::Ask(_) | Decision::No(_) => (Access::Read, Question::Read),
                }
            }
        };
        let label = crate::accesses::records::label(&self.store.state(), worktree);
        let message = format!("you cannot give access to {label}");
        (coordination.ensure_worktree(reach, caller, worktree, question, message)).await?;
        Ok(access)
    }

    async fn replica_snapshot(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        machine: &Member,
        caller: &Caller,
    ) -> Result<ReplicaSnapshot> {
        let repository = (daemon.repositories())
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let origin = repository.origin.clone().with_context(|| {
            format!(
                "repository {} has no origin that machine {} could clone",
                repository.display_name(),
                machine.name
            )
        })?;
        let worktree = &workspace.repository.worktree.id;
        // Ordered first, so the snapshot holds every change up to `synced`.
        let synced = self.order_for_replica(worktree, &workspace.path).await?.seq;
        let message = format!("Shoal replica of {} for {}", workspace.name, machine.name);
        let files = crate::git::checkpoint::Files::All;
        let snapshot = crate::git::checkpoint::snapshot(&workspace.path, &message, files).await?;
        let lookup = crate::git::default_branch::DefaultBranchLookup::Cached;
        let default = crate::git::default_branch::resolve(&repository.path, lookup).await?;
        let carried = (&snapshot.commit, default.as_str());
        if crate::git::clone_base::origin_lacks(&repository.path, carried).await? {
            let carrying = (machine, &repository, origin.as_str());
            (self.carry_files(daemon, carrying, &snapshot.commit, caller)).await?;
        }
        Ok(ReplicaSnapshot {
            origin,
            number: workspace.repository.worktree.number,
            name: workspace.name.clone(),
            head: snapshot.head,
            branch: snapshot.branch,
            files: snapshot.commit,
            synced,
        })
    }

    async fn list_replicas_on(
        &self,
        machine: &MemberId,
        held: &[WorktreeId],
        sent: &WorktreeId,
    ) -> Result<()> {
        let (machine, held, sent) = (machine.clone(), held.to_vec(), sent.clone());
        self.store
            .write(move |tx| {
                let listed = records::replicated_on(&tx.state(), &machine);
                for gone in super::forgotten(&listed, &held) {
                    records::forget_elsewhere(tx, &gone, &machine);
                }
                records::record_elsewhere(tx, &sent, &machine);
                Ok(())
            })
            .await
    }
}

pub(crate) async fn joined_machine(daemon: &dyn Daemon, id: &MemberId) -> Result<Member> {
    let machines = daemon.machines().other_machines().await;
    (machines.into_iter())
        .find(|machine| machine.id == *id)
        .with_context(|| format!("machine {id} is no other machine of this hub"))
}
