//! Giving back a worktree removed for every space, as `shoal restore w12`
//! asks. See `docs/design/spaces.md#restoring-a-removed-worktree`.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::{RestoredWorktree, WorktreeSelector};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_store::Write;
use shoal_store::workspace_records::StoredCheckout;

use super::records::{self, RemovedWorktree};
use crate::Spaces;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::model::{KeptWorktree, Space, Workspace};
use crate::restore::worktree::Kept;
use crate::time::UnixTime;
use crate::workspace::Holder;
use crate::workspace::commits::{NewPlace, NewRecord};
use crate::workspace::creation::ReplacedChat;

mod plan;

use plan::Opener;
pub(crate) use plan::spaces_left;

impl Spaces {
    /// Opens the worktree `selector` names again from its removal record,
    /// at its removal checkpoint. The transaction that records it gives each
    /// space left that had access to it that access back, with its hold.
    /// Its worker works there again when its agent never ran; one with a
    /// saved agent gets its access back and stays where its agent works.
    /// `caller`'s space opens it when no worker does and it held it. A
    /// worktree that fails to open before it is recorded keeps its record,
    /// which keeps its checkpoints; one recorded already is created again
    /// by the next restore of it.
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
        let worker = match &plan.opener {
            Opener::Worker(worker) => self.find_space(&worker.space_id).await?,
            Opener::Holder(_) => None,
        };
        Ok(RestoredWorktree {
            worktree: self.selected_worktree(&WorktreeSelector::Id(worktree.clone()))?,
            worker: worker.map(Box::new),
            warnings,
        })
    }

    /// Opens the worktree `id` again from its removal record for `holder`,
    /// a restored space that held it last, which holds it as it opens. The
    /// transaction that records it gives each space here that had access to
    /// it that access back.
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

    /// Refuses the restore of a space named `name` while the worktree `id`
    /// it held could not open again from its record: its repository must be
    /// here, and a worktree on a branch needs that branch to contain the
    /// removed HEAD. A worktree whose record expired or went refuses
    /// nothing.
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
            repository: &removed.repository_id,
            name,
            worktree: &worktree,
            disposable: false,
        };
        self.check_reopenable(daemon, kept).await
    }

    /// The spaces left that had access to the removed worktree `selector`
    /// names, one of which a restore's caller must control. For a worktree
    /// a restore recorded but did not create, those with access to it.
    pub fn restoring_spaces(&self, selector: &WorktreeSelector) -> Result<Vec<SpaceId>> {
        let state = self.store.state();
        if let Some(removed) = self.worktree_removal_record(selector)? {
            return Ok(spaces_left(&state, &removed));
        }
        // None for a worktree neither recorded nor here, whose restore says
        // how long records last.
        let Ok(found) = self.selected_worktree(selector) else {
            return Ok(Vec::new());
        };
        let accessors = crate::accesses::records::accessors(&state, &found.id);
        Ok(accessors.into_iter().map(|access| access.space).collect())
    }

    /// A worktree a restore recorded, whose creation failed, created again
    /// as a space with access to it, its worker first, acts in it.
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
            warnings: Vec::new(),
        })
    }

    /// The record of the removed worktree `selector` names, while it lasts.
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

    /// Whether the space `id` has neither a running agent nor a saved one.
    async fn never_ran_agent(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        if self.running_agent(daemon, id).await?.is_some() {
            return Ok(false);
        }
        let saved = self.saved_entries(id).await?;
        Ok(crate::spaces::sessions::newest_saved(&saved).is_none())
    }

    /// Opens `removed` for `opener` at its removal checkpoint. One recorded
    /// before its creation failed names the restore that creates it again.
    async fn reopen_removed(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedWorktree,
        opener: &Opener,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        let space = self.space(&SpaceSelector::id(opener.space())).await?;
        let worktree = self.kept_removed(removed)?;
        let kept = Kept {
            repository: &removed.repository_id,
            name: &space.name,
            worktree: &worktree,
            disposable: false,
        };
        let place = match opener {
            Opener::Worker(worker) => NewPlace::Replacing(Box::new(ReturningWorker {
                space: space.clone(),
                mode: worker.mode.clone(),
            })),
            Opener::Holder(access) => NewPlace::HeldBy(Holder {
                space: access.space_id.clone(),
                access: access.access,
                builds_on: removed.builds_on,
            }),
        };
        let new = NewRecord {
            id: Some(space.id.clone()),
            worktree: Some(removed.worktree_id.clone()),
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

    /// The worktree as its removal checkpoint keeps it.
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
            checkpoint,
            base: removed.base.clone(),
            head: removed.head.clone(),
            builds_on: removed.builds_on,
            setup_skipped: removed.setup_skipped,
        })
    }
}

/// The worker that works in its restored worktree again, as the workspace
/// it was, in the mode it had there.
#[derive(Debug)]
struct ReturningWorker {
    space: Space,
    mode: Option<ModeName>,
}

impl ReplacedChat for ReturningWorker {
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
