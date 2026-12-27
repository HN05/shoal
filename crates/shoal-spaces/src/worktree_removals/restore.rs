use anyhow::{Context as _, Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::{RestoredWorktree, ReturningWorker, WorktreeHold, WorktreeSelector};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_store::Write;
use shoal_store::workspace_records::StoredCheckout;

use super::records::{self, RemovedWorktree};
use crate::Spaces;
use crate::config::modes::{BuildOutputs, ModeName};
use crate::conversions::pending::ToDirectory;
use crate::conversions::to_directory::Moved;
use crate::daemon::Daemon;
use crate::model::{KeptWorktree, Space, Workspace};
use crate::restore::worktree::Kept;
use crate::time::UnixTime;
use crate::workspace::commits::{NewPlace, NewRecord};
use crate::workspace::creation::ReplacedChat;
use crate::workspace::{Holder, outputs};
use crate::worktree_numbers::Identity;

mod plan;

use plan::Opener;
pub(crate) use plan::spaces_left;

impl Spaces {
    /// A worktree that fails to open before it is recorded keeps its record,
    /// which keeps its checkpoints; one recorded already is created again by
    /// the next restore of it.
    pub async fn restore_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
        caller: Option<&SpaceId>,
    ) -> Result<RestoredWorktree> {
        let Some(removed) = self.worktree_removal_record(selector)? else {
            return self.create_restored_again(daemon, selector, caller).await;
        };
        let state = self.store.state();
        let present = shoal_store::spaces::worktree_row(&state, &removed.worktree_id).is_some();
        ensure!(
            !present,
            "worktree w{number} is still here, since its removal stopped partway; run shoal worktree rm w{number} again to finish it",
            number = removed.number
        );
        let agentless = match &removed.worker {
            Some(worker) => self.never_ran_agent(daemon, &worker.space_id).await?,
            None => false,
        };
        let plan = plan::plan(&self.store.state(), &removed, caller, agentless)?;
        let mut warnings = Vec::new();
        self.reopen_removed(daemon, &removed, &plan.opener, &mut warnings)
            .await?;
        let worktree = &removed.worktree_id;
        let (worker, returning) = match &plan.opener {
            Opener::Worker(worker) => (self.find_space(&worker.space_id).await?, None),
            Opener::Holder(_) => {
                let returned = self.return_worker(daemon, &removed).await;
                let returning = returned.unwrap_or_else(|error| {
                    warnings.push(format!(
                        "its worker did not move back into worktree w{}: {error:#}",
                        removed.number
                    ));
                    None
                });
                (None, returning)
            }
        };
        Ok(RestoredWorktree {
            worktree: self.selected_worktree(&WorktreeSelector::Id(worktree.clone()))?,
            worker: worker.map(Box::new),
            returning,
            warnings,
        })
    }

    /// Moves the worker of `removed`, which another space opened again, back
    /// into it, unless the worker went or works in another worktree since.
    async fn return_worker(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedWorktree,
    ) -> Result<Option<ReturningWorker>> {
        let Some(kept) = &removed.worker else {
            return Ok(None);
        };
        let Some(space) = self.find_space(&kept.space_id).await? else {
            return Ok(None);
        };
        if space.worktree().is_some() {
            return Ok(None);
        }
        let to = ToDirectory {
            mode: kept.mode.clone(),
            ..ToDirectory::new(ExecutionId::generate(), Some(removed.worktree_id.clone()))
        };
        let moved = self.move_space_to(daemon, &kept.space_id, to).await?;
        Ok(Some(ReturningWorker {
            number: space.number,
            name: space.name,
            after_turn: matches!(moved, Moved::AfterTurn),
        }))
    }

    pub(crate) async fn reopen_held_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &WorktreeId,
        holder: &SpaceId,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let selector = WorktreeSelector::Id(id.clone());
        let removed = (self.worktree_removal_record(&selector)?)
            .with_context(|| format!("no record of worktree {id} is kept"))?;
        let access = (removed.accesses.iter())
            .find(|access| access.space_id == *holder)
            .with_context(|| {
                format!(
                    "the record of worktree w{} keeps no access of {holder}",
                    removed.number
                )
            })?;
        let opener = Opener::Holder(access.clone());
        let reopened = self
            .reopen_removed(daemon, &removed, &opener, warnings)
            .await;
        reopened.with_context(|| match records::keeps(&self.store.state(), id) {
            true => format!(
                "its record keeps worktree w{number}; shoal restore w{number} opens it again",
                number = removed.number
            ),
            false => format!("worktree w{} did not open again", removed.number),
        })
    }

    pub(crate) async fn check_held_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &WorktreeId,
        name: &SpaceName,
    ) -> Result<()> {
        let removed = records::read(&self.store.state(), id);
        let Some(removed) = removed.filter(|removed| removed.expires_at > UnixTime::now()) else {
            return Ok(());
        };
        let worktree = self.kept_removed(&removed)?;
        let kept = Kept {
            space_labels: None,
            repository: &removed.repository_id,
            name,
            worktree: &worktree,
            disposable: false,
            outputs: BuildOutputs::Seeded,
        };
        self.check_reopenable(daemon, kept).await
    }

    pub fn restoring_spaces(&self, selector: &WorktreeSelector) -> Result<Vec<SpaceId>> {
        let state = self.store.state();
        if let Some(removed) = self.worktree_removal_record(selector)? {
            return Ok(spaces_left(&state, &removed));
        }
        // A worktree neither recorded nor here has no spaces; its restore says
        // how long records last.
        let Ok(found) = self.selected_worktree(selector) else {
            return Ok(Vec::new());
        };
        let accessors = crate::accesses::records::accessors(&state, &found.id);
        Ok(accessors.into_iter().map(|access| access.space).collect())
    }

    async fn create_restored_again(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
        caller: Option<&SpaceId>,
    ) -> Result<RestoredWorktree> {
        let found = self.selected_worktree(selector).with_context(|| {
            format!("no record of a removed worktree {selector} is kept; shoal worktree rm keeps one until its checkpoint expires")
        })?;
        let (worker, acting) = {
            let state = self.store.state();
            let pending = shoal_store::spaces::worktree_row(&state, &found.id)
                .is_some_and(|row| matches!(row.checkout, StoredCheckout::Pending { .. }));
            ensure!(
                pending,
                "worktree {selector} is here and was not removed; shoal restore takes a worktree shoal worktree rm removed"
            );
            let worker = (shoal_store::spaces::working_in(&state, &found.id).next())
                .map(|worker| worker.id.clone());
            let acting = (worker.clone())
                .or_else(|| crate::accesses::records::acting_in(&state, &found.id, caller))
                .with_context(|| format!("no space has access to worktree {selector}"))?;
            (worker, acting)
        };
        let workspace = self.workspace_in(&acting, &found.id).await?;
        Box::pin(self.create_pending_worktree_of(daemon, workspace)).await?;
        let worker = match worker {
            Some(worker) => self.find_space(&worker).await?,
            None => None,
        };
        Ok(RestoredWorktree {
            worktree: self.selected_worktree(&WorktreeSelector::Id(found.id.clone()))?,
            worker: worker.map(Box::new),
            returning: None,
            warnings: Vec::new(),
        })
    }

    fn worktree_removal_record(
        &self,
        selector: &WorktreeSelector,
    ) -> Result<Option<RemovedWorktree>> {
        let state = self.store.state();
        let removed = match selector {
            WorktreeSelector::Id(id) => records::read(&state, id),
            WorktreeSelector::Number(number) => records::numbered(&state, *number),
        };
        let Some(removed) = removed else {
            return Ok(None);
        };
        ensure!(
            removed.expires_at > UnixTime::now(),
            "the record of removed worktree {selector} expired with its checkpoint"
        );
        Ok(Some(removed))
    }

    async fn never_ran_agent(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if self.running_agent(daemon, id).await?.is_some() {
            return Ok(false);
        }
        let saved = self.saved_entries(id).await?;
        Ok(crate::spaces::sessions::newest_saved(&saved).is_none())
    }

    async fn reopen_removed(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedWorktree,
        opener: &Opener,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let space = self.space(&SpaceSelector::id(opener.space())).await?;
        let worktree = self.kept_removed(removed)?;
        let mode = match opener {
            Opener::Worker(worker) => worker.mode.as_ref(),
            Opener::Holder(_) => None,
        };
        let kept = Kept {
            space_labels: None,
            repository: &removed.repository_id,
            name: &space.name,
            worktree: &worktree,
            disposable: false,
            outputs: outputs::of_kept_mode(daemon, &removed.repository_id, mode).await?,
        };
        let place = match opener {
            Opener::Worker(worker) => NewPlace::Replacing(Box::new(AgentlessWorker {
                space: space.clone(),
                mode: worker.mode.clone(),
            })),
            Opener::Holder(access) => NewPlace::HeldBy(Holder {
                space: access.space_id.clone(),
                access: access.access,
                hold: Some(WorktreeHold::default()),
                builds_on: removed.builds_on,
                replica: None,
            }),
        };
        let new = NewRecord {
            id: Some(space.id.clone()),
            worktree: Some(Identity::unnumbered(removed.worktree_id.clone())),
            path: None,
            place,
        };
        let reopening = Box::pin(self.reopen_kept(daemon, kept, new, warnings));
        let Err(error) = reopening.await else {
            return Ok(());
        };
        let state = self.store.state();
        let recorded = shoal_store::spaces::worktree_row(&state, &removed.worktree_id).is_some();
        ensure!(recorded, error);
        Err(error.context(format!(
            "worktree w{} is recorded with its accesses but was not created; shoal restore w{} creates it again",
            removed.number, removed.number
        )))
    }

    fn kept_removed(&self, removed: &RemovedWorktree) -> Result<KeptWorktree> {
        let state = self.store.state();
        let checkpoint = crate::workspace::checkpoints::rows::get(
            &state,
            &removed.worktree_id,
            removed.checkpoint,
        )
        .with_context(|| {
            format!(
                "checkpoint {} of removed worktree w{} is gone",
                removed.checkpoint, removed.number
            )
        })?;
        Ok(KeptWorktree {
            labels: removed.labels.clone(),
            checkpoint,
            base: removed.base.clone(),
            head: removed.head.clone(),
            builds_on: removed.builds_on,
            setup_skipped: removed.setup_skipped,
            number: None,
        })
    }
}

#[derive(Debug)]
struct AgentlessWorker {
    space: Space,
    mode: Option<ModeName>,
}

impl ReplacedChat for AgentlessWorker {
    fn mode(&self) -> Option<&ModeName> {
        self.mode.as_ref()
    }

    fn workspace(&self, record: Workspace) -> Workspace {
        Workspace {
            id: self.space.id.clone(),
            number: self.space.number,
            name: self.space.name.clone(),
            mode: self.mode.clone(),
            narrowing: self.space.narrowing,
            ..record
        }
    }

    fn replace_chat(&self, tx: &Write<'_>) -> Result<()> {
        crate::spaces::records::set_mode(tx, &self.space.id, self.mode.clone())
    }
}
