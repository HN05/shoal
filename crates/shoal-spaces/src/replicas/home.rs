//! The home's side: what it sends a machine that makes a replica of one of
//! its worktrees.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{ReplicaSnapshot, SentReplica};
use shoal_protocol::space_names::SpaceSelector;

use super::{Sent, WorktreeCopy, records};
use crate::{Spaces, daemon::Daemon, model::Workspace, scope::Caller};

impl Spaces {
    /// `held` is what `to` has of this machine's worktrees, which the home
    /// lists for it from then on.
    pub async fn send_replica(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        (to, held): (&MemberId, &[WorktreeId]),
        caller: &Caller,
    ) -> Result<SentReplica> {
        let workspace = self.readable_worktree(daemon, space).await?;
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
        Ok(SentReplica { worktree, snapshot })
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

async fn joined_machine(daemon: &dyn Daemon, id: &MemberId) -> Result<Member> {
    let machines = daemon.machines().other_machines().await;
    (machines.into_iter())
        .find(|machine| machine.id == *id)
        .with_context(|| format!("machine {id} is no other machine of this hub"))
}
