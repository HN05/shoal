use super::{Holder, PendingWorktree, ReplacedChat, worktree_row};
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::fsutil::off_runtime;
use crate::model::{Access, Workspace, WorktreeHold};
use crate::workspace::{availability, ownership::claims_git_dir, stack};
use crate::{Spaces, spaces, store, tree};
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_refs::BranchName;

impl Spaces {
    pub(in crate::workspace) async fn insert_placed(
        &self,
        daemon: &dyn Daemon,
        record: Workspace,
        base_branch: Option<BranchName>,
        placement: Placement,
        (worktree, chosen): (WorktreePlan, bool),
    ) -> Result<RecordedWorkspace> {
        let inserted = Inserted {
            placement,
            chosen,
            worktree,
        };
        self.insert_workspace_as(daemon, record, base_branch, inserted)
            .await
    }

    pub(in crate::workspace) async fn placement(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        place: crate::workspace::commits::NewPlace,
    ) -> Result<Placement> {
        use crate::workspace::commits::NewPlace;
        Ok(match place {
            NewPlace::Below { parent, access } => {
                Placement::Below(self.parent_link(daemon, parent).await?, access)
            }
            NewPlace::HeldBy(holder) => Placement::Holding(holder),
            NewPlace::Replacing(chat) => Placement::Replacing(chat),
        })
    }

    pub(in crate::workspace) async fn insert_in_task(
        &self,
        daemon: &dyn Daemon,
        record: Workspace,
        pending: PendingWorktree,
        claim: RecordClaim,
    ) -> Result<RecordedWorkspace> {
        let inserted = Inserted {
            placement: Placement::TakingTask(claim),
            chosen: true,
            worktree: WorktreePlan::Create(pending),
        };
        self.insert_workspace_as(daemon, record, None, inserted)
            .await
    }

    pub(super) async fn insert_workspace_as(
        &self,
        daemon: &dyn Daemon,
        record: Workspace,
        base_branch: Option<BranchName>,
        Inserted {
            placement,
            chosen,
            worktree,
        }: Inserted,
    ) -> Result<RecordedWorkspace> {
        let record = match &placement {
            Placement::Replacing(converting) => converting.workspace(record),
            Placement::Below(..) | Placement::TakingTask(_) | Placement::Holding(..) => record,
        };
        ensure!(
            worktree.plan().is_some() == record.checkout.is_pending(),
            "a workspace records the plan of its worktree exactly while it is pending"
        );
        let marker = match record.checkout.git_dir().map(std::path::Path::to_owned) {
            Some(git_dir) => {
                off_runtime::run(move || shoal_daemon_base::ownership::marked_owner(&git_dir))
                    .await?
            }
            None => None,
        };
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let records = self.records.clone();
        let wanted = Wanted::exclusive(ClaimKind::Creation, [&record.repository.worktree.id]);
        let creating = matches!(worktree, WorktreePlan::Create(_));
        let inserted = Inserted {
            placement,
            chosen,
            worktree,
        };
        let insert = move |tx: &shoal_store::Write<'_>| {
            record_workspace(
                tx,
                record,
                base_branch,
                inserted,
                marker.as_deref(),
                &held,
                &*records,
            )
        };
        let (creation, (workspace, follow_ups)) = if creating {
            let (claim, recorded) = self
                .claims
                .try_take_recorded(wanted, move |tx, _| insert(tx).map(Some))
                .await?
                .context("another attempt is creating the workspace's worktree")?;
            (Some(claim), recorded)
        } else {
            (None, self.store.write(insert).await?)
        };
        self.follow_up(daemon, follow_ups).await?;
        Ok(RecordedWorkspace {
            workspace,
            creation,
        })
    }
}

fn record_workspace(
    tx: &shoal_store::Write<'_>,
    record: Workspace,
    base_branch: Option<BranchName>,
    Inserted {
        placement,
        chosen,
        worktree,
    }: Inserted,
    marker: Option<&str>,
    held: &[crate::removing::Removing; 2],
    records: &dyn crate::daemon::Records,
) -> Result<(Workspace, FollowUps)> {
    let replaced = match &placement {
        Placement::Replacing(_) => Some(&record.id),
        Placement::Below(..) | Placement::TakingTask(_) | Placement::Holding(..) => None,
    };
    availability::ensure_branch_available(
        &tx.state(),
        record.repository_id(),
        record.branch().map(BranchName::as_str),
        replaced,
    )?;
    store::ensure_path_unrecorded(&tx.state(), &record.path)?;
    if chosen {
        availability::ensure_directory_free(&tx.state(), &record.path)?;
    }
    let destinations = records.repositories().move_destinations(&tx.state())?;
    availability::ensure_path_outside_moves(&destinations, &record.path)?;
    let workspaces = shoal_store::spaces::workspaces_among(&tx.state(), None)?;
    for workspace in workspaces {
        let claimed = record
            .checkout
            .git_dir()
            .is_some_and(|git_dir| claims_git_dir(&workspace, git_dir, marker));
        ensure!(
            !claimed,
            "Git worktree is already owned by {}; restore its recorded path",
            workspace.name
        );
    }
    let base_worktree = match &base_branch {
        Some(branch) => stack::base_on(&tx.state(), record.repository_id(), branch),
        None => None,
    };
    match &placement {
        // Recorded first, so the workspace's creation names it.
        Placement::Below(parent, _) => {
            tree::place_opened(tx, Some(record.repository_id()), &record.id, parent, held)?;
        }
        Placement::Holding(..) => ensure_holder_stays(&tx.state(), &record.id, held)?,
        Placement::Replacing(_) | Placement::TakingTask(_) => {}
    }
    let (access, hold) = match &placement {
        Placement::Holding(holder) => (holder.access, holder.hold.clone()),
        Placement::Below(_, access) => (*access, Some(WorktreeHold::default())),
        Placement::Replacing(_) | Placement::TakingTask(_) => {
            (Access::Write, Some(WorktreeHold::default()))
        }
    };
    let mut record = record;
    let worktree_plan = (base_worktree.as_ref(), worktree.plan());
    worktree_row::record_worktree(tx, &mut record, (access, hold), worktree_plan)?;
    let worktree = record.repository.worktree.id.clone();
    if let Placement::Holding(Holder {
        replica: Some(replica),
        ..
    }) = &placement
    {
        ensure!(
            replica.worktree_id == worktree,
            "a replica records the worktree it is"
        );
        crate::replicas::records::record_replica(tx, replica.clone());
    }
    // Named first, so a conversion's event names the worktree. A
    // new space's record names it from the start.
    if !matches!(placement, Placement::Holding(..)) {
        spaces::records::work_in(tx, &record.id, Some(&worktree));
    }
    let (number, follow_ups) = match placement {
        Placement::Holding(..) => {
            let number = shoal_store::spaces::space(&tx.state(), &record.id)
                .context("the space that holds the worktree went")?
                .number
                .unwrap_or_default();
            (number, FollowUps::default())
        }
        Placement::Replacing(converting) => {
            converting.replace_chat(tx)?;
            (record.number, FollowUps::default())
        }
        Placement::TakingTask(claim) => {
            let number = crate::tasks::take_for_workspace(tx, &record.id)?;
            claim(tx)?;
            (number, FollowUps::default())
        }
        Placement::Below(..) => spaces::records::record_opened(
            tx,
            records,
            &spaces::records::NewSpace {
                labels: &record.labels,
                id: &record.id,
                repository_id: Some(record.repository_id()),
                name: &record.name,
                number: record.number,
                mode: record.mode.as_ref(),
                narrowing: &record.narrowing,
                created_at: crate::time::UnixTime::now(),
                root_dir: None,
                worktree: Some(&record.repository.worktree.id),
                disposable: record.disposable,
                hidden: false,
            },
        )?,
    };
    records
        .repositories()
        .touch_repository(tx, record.repository_id())?;
    record.parent = tree::parent(&tx.read(), &record.id)?;
    Ok((Workspace { number, ..record }, follow_ups))
}

/// The removal would leave the worktree behind.
fn ensure_holder_stays(
    state: &shoal_store::State,
    holder: &shoal_ids::space_ids::SpaceId,
    held: &[crate::removing::Removing; 2],
) -> Result<()> {
    if !held.iter().any(|removing| removing.reserved(holder)) {
        return Ok(());
    }
    let name = shoal_store::spaces::space(state, holder)
        .map_or_else(|| holder.to_string(), |space| space.record.name.to_string());
    anyhow::bail!("{name} is being removed")
}

/// Records the claim that owns a job's workspace.
pub type RecordClaim = Box<dyn FnOnce(&shoal_store::Write<'_>) -> Result<()> + Send>;

pub(super) struct Inserted {
    pub(super) placement: Placement,
    pub(super) chosen: bool,
    pub(super) worktree: WorktreePlan,
}

pub(in crate::workspace) enum Placement {
    Below(tree::Parent, Access),
    Replacing(Box<dyn ReplacedChat>),
    TakingTask(RecordClaim),
    Holding(Holder),
}

pub(in crate::workspace) struct RecordedWorkspace {
    pub(in crate::workspace) workspace: Workspace,
    pub(in crate::workspace) creation: Option<Claim>,
}

#[cfg(test)]
mod tests;

pub(in crate::workspace) enum WorktreePlan {
    Adopted,
    Create(PendingWorktree),
    Deferred(PendingWorktree),
}

impl WorktreePlan {
    pub(in crate::workspace) fn pending(plan: PendingWorktree, deferred: bool) -> Self {
        if deferred {
            Self::Deferred(plan)
        } else {
            Self::Create(plan)
        }
    }

    fn plan(&self) -> Option<&PendingWorktree> {
        match self {
            Self::Adopted => None,
            Self::Create(plan) | Self::Deferred(plan) => Some(plan),
        }
    }
}
