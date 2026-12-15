use super::{PendingWorktree, ReplacedChat, worktree_row};
use crate::fsutil::off_runtime;
use crate::model::Workspace;
use crate::workspace::{availability, ownership::claims_git_dir, stack};
use crate::{Spaces, spaces, store, tree};
use anyhow::{Result, ensure};
use shoal_refs::BranchName;

impl Spaces {
    pub(in crate::workspace) async fn insert_workspace(
        &self,
        record: Workspace,
        base_branch: Option<BranchName>,
        parent: tree::Parent,
        pending: Option<PendingWorktree>,
        chosen: bool,
    ) -> Result<Workspace> {
        let inserted = Inserted {
            placement: Placement::Below(parent),
            chosen,
            pending,
        };
        self.insert_workspace_as(record, base_branch, inserted)
            .await
    }

    pub(in crate::workspace) async fn insert_in_task(
        &self,
        record: Workspace,
        pending: PendingWorktree,
    ) -> Result<Workspace> {
        let inserted = Inserted {
            placement: Placement::TakingTask,
            chosen: true,
            pending: Some(pending),
        };
        self.insert_workspace_as(record, None, inserted).await
    }

    pub(super) async fn insert_workspace_as(
        &self,
        record: Workspace,
        base_branch: Option<BranchName>,
        Inserted {
            placement,
            chosen,
            pending,
        }: Inserted,
    ) -> Result<Workspace> {
        let record = match &placement {
            Placement::Replacing(converting) => converting.workspace(record),
            Placement::Below(_) | Placement::TakingTask => record,
        };
        ensure!(
            pending.is_some() == record.checkout.is_pending(),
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
        let inserted = Inserted {
            placement,
            chosen,
            pending,
        };
        self.store
            .write(move |tx| {
                record_workspace(
                    tx,
                    record,
                    base_branch,
                    inserted,
                    marker.as_deref(),
                    &held,
                    &*records,
                )
            })
            .await
    }
}

fn record_workspace(
    tx: &shoal_store::Write<'_>,
    record: Workspace,
    base_branch: Option<BranchName>,
    Inserted {
        placement,
        chosen,
        pending,
    }: Inserted,
    marker: Option<&str>,
    held: &[crate::removing::Removing; 2],
    records: &dyn crate::daemon::Records,
) -> Result<Workspace> {
    let replaced = match &placement {
        Placement::Replacing(_) => Some(&record.id),
        Placement::Below(_) | Placement::TakingTask => None,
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
    // Recorded first, so the workspace's creation names it.
    if let Placement::Below(parent) = &placement {
        tree::place_opened(tx, Some(record.repository_id()), &record.id, parent, held)?;
    }
    let mut record = record;
    worktree_row::record_worktree(
        tx,
        &mut record,
        base_worktree.as_ref(),
        pending.as_ref(),
    )?;
    // Named first, so a conversion's event names the worktree. A
    // new space's record names it from the start.
    spaces::records::work_in(tx, &record.id, Some(&record.repository.worktree.id));
    let number = match &placement {
        Placement::Replacing(converting) => {
            converting.replace_chat(tx)?;
            record.number
        }
        Placement::TakingTask => crate::tasks::take_for_workspace(tx, &record.id)?,
        Placement::Below(_) => spaces::records::record(
            tx,
            records,
            &spaces::records::NewSpace {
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
    Ok(Workspace { number, ..record })
}

pub(super) struct Inserted {
    pub(super) placement: Placement,
    pub(super) chosen: bool,
    pub(super) pending: Option<PendingWorktree>,
}

pub(super) enum Placement {
    Below(tree::Parent),
    Replacing(Box<dyn ReplacedChat>),
    TakingTask,
}
