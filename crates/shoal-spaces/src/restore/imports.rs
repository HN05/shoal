use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Caller;
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::repository::Selector;
use shoal_protocol::transcripts::CarriedSessionFile;
use shoal_protocol::transfer::PackedWatches;
use shoal_refs::CommitId;
use shoal_store::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::newer_copy;
use crate::daemon::ClaimFailure;
use crate::refusal::{Reason, Refusal};
use crate::transfer::{CarriedFile, Claim};
use crate::workspace_files::carried as carried_files;
use crate::{
    git,
    model::{
        Checkpoint, Head, RefWorktree, RemovedSpace, Repository, RestoredSpace, SpaceRef, TakenOver,
    },
    time::UnixTime,
    workspace::checkpoints,
};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct SpaceImport {
    pub notice_sequence: shoal_protocol::hub::notices::NoticeSequence,
    /// The threads numbered in the space, which a copy takes none of.
    pub threads: Vec<serde_json::Value>,
    /// What the package's source had heard of the parties of those threads.
    pub heard: BTreeMap<SpaceId, shoal_protocol::hub::notices::Heard>,
    pub files: Vec<CarriedFile>,
    pub repository: Option<Selector>,
    pub bundle: Option<PathBuf>,
    pub prerequisite: Option<String>,
    pub space: RemovedSpace,
    pub copy: bool,
    pub session_files: Vec<CarriedSessionFile>,
    pub watches: Option<PackedWatches>,
    /// The copies stand in for the originals as its parent and, for a workspace
    /// on its parent's branch, as the branch it builds on.
    pub copies: BTreeMap<SpaceId, SpaceId>,
    /// The recorded spaces stay its parent and the workspace a chat ran in
    /// though they open only after this import.
    pub recorded: BTreeSet<SpaceId>,
    pub claim: Claim,
}

/// What the package carries of the space beside its removal record.
struct Carried {
    notice_sequence: shoal_protocol::hub::notices::NoticeSequence,
    watches: Option<PackedWatches>,
    threads: Vec<serde_json::Value>,
    files: Vec<CarriedFile>,
    heard: BTreeMap<SpaceId, shoal_protocol::hub::notices::Heard>,
    /// The repository the package names, which the code its threads point
    /// at is in.
    repository: Option<shoal_ids::repository_ids::RepositoryId>,
}

impl Spaces {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn import_space(
        &self,
        daemon: &dyn Daemon,
        import: SpaceImport,
    ) -> Result<RestoredSpace> {
        self.import_below(daemon, import, None).await
    }

    pub(super) async fn import_below(
        &self,
        daemon: &dyn Daemon,
        mut import: SpaceImport,
        parent: Option<SpaceRef>,
    ) -> Result<RestoredSpace> {
        import.space.completed = false;
        let chosen = parent.as_ref().map(|parent| SpaceSelector::id(&parent.id));
        let recorded = self.record_import(daemon, import, parent).await?;
        let id = recorded.removed.space_id;
        if let Some(taken_over) = &recorded.taken_over {
            self.arriving_takeovers.claimed(&id, &id, taken_over);
        }
        let mut restored = (self.reopen_space(
            daemon,
            &SpaceSelector::id(&id),
            chosen.as_ref(),
            Caller::root(),
            super::Source::Import,
        ))
        .await
        .with_context(|| {
            format!("Shoal recorded the imported space as removed. Run shoal restore {id} to retry")
        })?;
        restored.taken_over = recorded.taken_over;
        Ok(restored)
    }

    /// An error leaves no record. The claim of a move through the hub, or of a
    /// takeover, makes the space this machine's, so one the hub refused forgets
    /// the record, and an import whose claim stood, or may have, keeps the
    /// record for `shoal restore`. A move's import records that it claims the
    /// space with the record, so a claim whose answer never came stays recorded
    /// for the restore to repeat.
    pub(super) async fn record_import(
        &self,
        daemon: &dyn Daemon,
        import: SpaceImport,
        parent: Option<SpaceRef>,
    ) -> Result<RecordedImport> {
        let id = import.space.space_id.clone();
        let claim = import.claim.clone();
        let package_sequence = import.notice_sequence.issued;
        // Held until the hub answers, so no restore or move of the record
        // runs before this import knows what its claim did.
        let _record = self.claim_removal_records([&id]).await?;
        let recorded = (self.record_package(daemon, import, parent).await)
            .map_err(|error| Refusal::wrap(Reason::NotImported, error))?;
        // The claim lets the machine it moves from delete its copy.
        if let Err(error) = self.store.sync().await {
            self.forget_unclaimed(&recorded.removed.space_id).await;
            return Err(Refusal::wrap(Reason::NotImported, error));
        }
        let claimed = match &claim {
            Claim::Plain => {
                // The machine it moves from keeps it until this import is
                // done.
                daemon.claims().claim_space(&id).await?;
                return Ok(recorded);
            }
            Claim::Move(ticket) => daemon.claims().claim_moved(&id, ticket).await,
            Claim::Takeover => {
                daemon
                    .claims()
                    .claim_taken_over(&id, package_sequence)
                    .await
            }
        };
        match claimed {
            Ok(()) => {
                if let Claim::Move(ticket) = &claim {
                    self.import_claimed(&id, ticket).await?;
                    self.arriving_moves.claimed(ticket, &id, &());
                }
                Ok(recorded)
            }
            Err(ClaimFailure::Refused(error) | ClaimFailure::Unreachable(error)) => {
                self.forget_unclaimed(&id).await;
                let error = error.context("the hub rejected this machine's claim to the space");
                Err(Refusal::wrap(Reason::NotImported, error))
            }
            Err(ClaimFailure::Unknown(error)) => Err(error.context(format!(
                "Shoal could not confirm whether the hub accepted the claim. This machine kept the record. Retry with shoal restore {id}"
            ))),
        }
    }

    async fn import_claimed(&self, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
        let (space, ticket) = (id.clone(), ticket.clone());
        (self.store)
            .write(move |tx| crate::removed_operations::finish_import(tx, &space, &ticket))
            .await
    }

    /// The space's checkpoint and kept session files expire with no record to
    /// own them.
    pub(crate) async fn forget_unclaimed(&self, id: &SpaceId) {
        let space = id.clone();
        let forgotten = (self.store).write(move |tx| super::records::forget_moved(tx, &space));
        if let Err(error) = forgotten.await {
            crate::log!("forget the unclaimed import of space {id}: {error:#}");
        }
    }

    async fn record_package(
        &self,
        daemon: &dyn Daemon,
        import: SpaceImport,
        parent: Option<SpaceRef>,
    ) -> Result<RecordedImport> {
        self.ensure_not_here(&import.space.space_id, import.copy)
            .await?;
        let carried = Carried {
            notice_sequence: import.notice_sequence,
            watches: import.watches,
            threads: import.threads,
            files: import.files,
            heard: import.heard,
            repository: import.space.repository_id.clone(),
        };
        let repo = match &import.repository {
            Some(selector) => Some(
                daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(selector))
                    .await?,
            ),
            None => None,
        };
        let prerequisite = import.prerequisite.as_deref();
        let space = self.below_copies(import.space, &import.copies).await?;
        let here = Here {
            repo: repo.as_ref(),
            recorded: &import.recorded,
            chosen_parent: parent,
        };
        let removed = (self.recorded_here(daemon, here, prerequisite, space)).await?;
        // Read before the gates, which a slow remote would otherwise hold.
        let pushed = match &import.claim {
            Claim::Takeover => newer_copy::read_pushed(repo.as_ref(), &removed).await,
            Claim::Plain | Claim::Move(_) => newer_copy::PushedTip::NoBranch,
        };
        // A repository move holds this gate; the checkout may have moved.
        let locked = match &repo {
            Some(repo) => Some(
                daemon
                    .repositories()
                    .lock_repository(crate::repository::Selector::from(&repo.id))
                    .await?,
            ),
            None => None,
        };
        let repo = locked.as_ref().map(|(repo, _git)| repo);
        let _refs = self.gates.lock_checkpoints().await;
        if let Some(kept) = removed.worktree.as_deref() {
            let repo = repo.context("a workspace belongs to a repository")?;
            let bundle = import.bundle.as_deref();
            self.save_imported_checkpoint(repo, bundle, &kept.checkpoint.commit)
                .await?;
        }
        let removed = match import.copy {
            true => self.copied_record(repo, removed).await?,
            false => removed,
        };
        let ticket = match &import.claim {
            Claim::Move(ticket) => Some(ticket),
            Claim::Plain | Claim::Takeover => None,
        };
        let (recording, taken_over) = match &import.claim {
            Claim::Takeover => {
                let newer = newer_copy::newer_copy(repo, removed, pushed).await?;
                ((newer.removed, newer.kept_package), Some(newer.taken_over))
            }
            Claim::Plain | Claim::Move(_) => ((removed, None), None),
        };
        let (removed, kept) = self
            .record_imported(daemon, recording, &import.session_files, ticket, carried)
            .await?;
        let taken_over = taken_over.map(|taken_over| newer_copy::keeping(taken_over, kept));
        Ok(RecordedImport {
            removed,
            taken_over,
        })
    }

    /// Refuses while a space here has the ID, whose kept session files and
    /// record the import would replace.
    pub(super) async fn ensure_not_here(&self, id: &SpaceId, copy: bool) -> Result<()> {
        if copy {
            return Ok(());
        }
        if let Some(here) = self.find_space(id).await? {
            let (name, number) = (&here.name, here.number);
            bail!(
                "{name} already exists on this machine as {number}. To keep both spaces, \
                 export the source space with shoal move <space> --keep -o <file> and import that copy. \
                 To replace {number}, first verify that the archive contains all the work you need. \
                 Then run shoal rm {number} --wait on this machine and retry the import",
                number = shoal_selectors::Selector::from(number)
            );
        }
        Ok(())
    }

    async fn recorded_here(
        &self,
        daemon: &dyn Daemon,
        here: Here<'_>,
        prerequisite: Option<&str>,
        removed: RemovedSpace,
    ) -> Result<RemovedSpace> {
        let repo = here.repo;
        if let (Some(commit), Some(repo)) = (prerequisite, repo) {
            self.fetch_missing(daemon, repo, &commit.into()).await?;
        }
        self.imported_record(daemon, here, removed).await
    }

    async fn below_copies(
        &self,
        mut removed: RemovedSpace,
        copies: &BTreeMap<SpaceId, SpaceId>,
    ) -> Result<RemovedSpace> {
        let parent = removed.parent.clone();
        if let Some(copy) = self.copy_among(copies, &parent.id).await? {
            on_copied_base(&mut removed, &parent, &copy);
            removed.parent = copy;
        }
        Ok(removed)
    }

    async fn copy_among(
        &self,
        copies: &BTreeMap<SpaceId, SpaceId>,
        id: &SpaceId,
    ) -> Result<Option<SpaceRef>> {
        let Some(copy) = copies.get(id) else {
            return Ok(None);
        };
        if let Some(open) = self.find_space(copy).await? {
            return Ok(Some(open.space_ref()));
        }
        let recorded = (self.removed_space(&SpaceSelector::id(copy)).await)
            .with_context(|| format!("the copy of {id} is no longer here"))?;
        Ok(Some(recorded_ref(&recorded)))
    }

    pub(crate) async fn fetch_missing(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        commit: &CommitId,
    ) -> Result<()> {
        if git::has_commit(&repo.path, commit.as_str()).await? {
            return Ok(());
        }
        daemon
            .syncs()
            .fetch_default_branch(&repo.id)
            .await
            .context("fetch the default branch the export builds on")
    }

    async fn imported_record(
        &self,
        daemon: &dyn Daemon,
        here: Here<'_>,
        removed: RemovedSpace,
    ) -> Result<RemovedSpace> {
        let repo = here.repo;
        let settings = daemon
            .settings()
            .space_settings_in(repo.map(|repo| &repo.id))
            .await?;
        let retention = settings.cleanup.restore.retention();
        let expires_at = UnixTime::now() + retention;
        let parent = match here.chosen_parent {
            Some(parent) => parent,
            None => {
                self.package_parent(daemon, removed.parent, here.recorded)
                    .await?
            }
        };
        let mut removed = RemovedSpace {
            repository_id: repo.map(|repo| repo.id.clone()),
            expires_at,
            parent,
            ..removed
        };
        removed.root_dir = match repo {
            Some(_) => None,
            None => Some(daemon.repositories().prepare_chat_root().await?),
        };
        match (removed.worktree.as_deref_mut(), repo) {
            (Some(kept), Some(repo)) => {
                kept.checkpoint.repository_id = repo.id.clone();
                kept.checkpoint.expires_at = expires_at;
            }
            (Some(_), None) => bail!("a worktree belongs to a repository"),
            (None, _) => {}
        }
        Ok(removed)
    }

    async fn package_parent(
        &self,
        daemon: &dyn Daemon,
        parent: SpaceRef,
        recorded: &BTreeSet<SpaceId>,
    ) -> Result<SpaceRef> {
        if parent.id.is_root()
            || recorded.contains(&parent.id)
            || self.find_space(&parent.id).await?.is_some()
            || daemon.hub().space_elsewhere(&parent.id).await.is_some()
        {
            Ok(parent)
        } else {
            Ok(SpaceRef::root())
        }
    }

    /// The caller holds the repository's Git gate.
    async fn copied_record(
        &self,
        repo: Option<&Repository>,
        removed: RemovedSpace,
    ) -> Result<RemovedSpace> {
        let removed = RemovedSpace {
            space_id: SpaceId::generate(),
            ..removed
        };
        match removed.worktree.as_deref() {
            Some(_) => {
                let repo = repo.context("a workspace belongs to a repository")?;
                self.copied_workspace(repo, removed).await
            }
            None => Ok(removed),
        }
    }

    /// A disposable copy's restore creates that branch, as it does every
    /// disposable workspace's. The caller holds the repository's Git gate, so a
    /// concurrent import takes another branch.
    async fn copied_workspace(
        &self,
        repo: &Repository,
        mut removed: RemovedSpace,
    ) -> Result<RemovedSpace> {
        let disposable = removed.disposable;
        let kept = removed.kept_worktree_mut()?;
        kept.checkpoint.worktree_id = WorktreeId::generate();
        kept.number = None;
        let name = match kept.head.clone() {
            Head::Branch(branch) => {
                let branch = self.copy_branch(repo, branch.as_str()).await?;
                if !disposable {
                    let head = kept.checkpoint.head.as_str();
                    git::branch::create(&repo.path, &branch, head).await?;
                }
                kept.checkpoint.branch = Some(branch.as_str().into());
                kept.head = Head::Branch(branch.clone());
                SpaceName::derive(branch.as_str(), "workspace")
            }
            Head::Commit(_) => removed.name.clone(),
        };
        Ok(RemovedSpace {
            name,
            links: removed.links.copied(),
            ..removed
        })
    }

    /// The caller holds the repository's Git gate and the checkpoint gate.
    async fn save_imported_checkpoint(
        &self,
        repo: &Repository,
        bundle: Option<&Path>,
        commit: &CommitId,
    ) -> Result<()> {
        let reference = git::checkpoint::reference(commit);
        match bundle {
            Some(bundle) => git::bundle::fetch(&repo.path, bundle, &reference).await,
            None => git::checkpoint::save(&repo.path, &reference, commit)
                .await
                .with_context(|| format!("the default branch has no commit {commit}")),
        }
    }

    /// Keeps the agents' `session_files` and the attached files before it
    /// records the space. A failure keeps none of them. The caller holds the
    /// checkpoint gate, and for a space of a repository its Git gate.
    async fn record_imported(
        &self,
        daemon: &dyn Daemon,
        (removed, kept): (RemovedSpace, Option<Checkpoint>),
        session_files: &[CarriedSessionFile],
        ticket: Option<&MoveTicket>,
        carried: Carried,
    ) -> Result<(RemovedSpace, Option<CheckpointNumber>)> {
        let removed = self
            .keep_imported_sessions(daemon, removed, session_files)
            .await?;
        let arrivals = match self.keep_arrivals(daemon, &removed, carried.files).await {
            Ok(arrivals) => arrivals,
            Err(error) => {
                let _ = self.discard_imported_sessions(daemon, &removed).await;
                return Err(error);
            }
        };
        let (record, ticket) = (removed.clone(), ticket.cloned());
        let files = arrivals.files.clone();
        let records = self.records.clone();
        let recording = move |tx: &Write<'_>| {
            let id = record.space_id.clone();
            let here = record.repository_id.clone();
            let files = carried_files::record_arrived(tx, &record, files)?;
            let kept = record_import(tx, (record, kept), ticket.as_ref())?;
            let arrived = crate::threads::carried::Arrived {
                repositories: crate::threads::carried::Repositories {
                    there: carried.repository.as_ref(),
                    here: here.as_ref(),
                },
                files: &files,
            };
            crate::threads::carried::unpack(tx, &id, &carried.threads, arrived)?;
            records.notices().keep_heard(tx, &id, carried.heard);
            records
                .notices()
                .continue_notice_sequence(tx, &id, carried.notice_sequence)?;
            if let Some(watches) = carried.watches {
                let now = UnixTime::now();
                (records.saved_watches()).unpack_watches(tx, &id, watches, now)?;
            }
            Ok(kept)
        };
        match self.store.write(recording).await {
            Ok(kept) => Ok((removed, kept)),
            Err(error) => {
                arrivals.discard().await;
                let _ = self.discard_imported_sessions(daemon, &removed).await;
                Err(error)
            }
        }
    }
}

pub struct RecordedImport {
    pub removed: RemovedSpace,
    pub taken_over: Option<TakenOver>,
}

struct Here<'a> {
    chosen_parent: Option<SpaceRef>,
    repo: Option<&'a Repository>,
    recorded: &'a BTreeSet<SpaceId>,
}

fn recorded_ref(removed: &RemovedSpace) -> SpaceRef {
    let branch = match (removed.worktree.as_deref(), removed.preparing.as_deref()) {
        (Some(kept), _) => Some(kept.head.branch().cloned()),
        (None, Some(preparation)) => Some(Some(preparation.branch.clone())),
        (None, None) => None,
    };
    let worktree = branch.map(|branch| RefWorktree { branch });
    SpaceRef {
        id: removed.space_id.clone(),
        name: removed.name.clone(),
        worktree,
    }
}

fn on_copied_base(removed: &mut RemovedSpace, parent: &SpaceRef, copy: &SpaceRef) {
    if let Some(kept) = removed.worktree.as_deref_mut()
        && let Some(base) = &mut kept.base
        && let (Some(original), Some(branch)) = (parent.branch(), copy.branch())
        && base.reference.as_deref() == Some(git::local_ref(original).as_str())
    {
        base.reference = Some(git::local_ref(branch));
    }
}

fn record_import(
    tx: &Write<'_>,
    (mut removed, kept): (RemovedSpace, Option<Checkpoint>),
    ticket: Option<&MoveTicket>,
) -> Result<Option<CheckpointNumber>> {
    let id = &removed.space_id;
    ensure!(
        !shoal_store::spaces::exists(&tx.state(), id),
        "a space with the ID {id} is already here"
    );
    if let Some(repository) = &removed.repository_id {
        ensure!(
            !crate::store::repository_removing(&tx.state(), repository),
            "the repository is being removed"
        );
    }
    let kept = (kept.as_ref()).map(|kept| checkpoints::insert_numbered(tx, kept));
    if let Some(worktree) = removed.worktree.as_deref_mut() {
        let checkpoint = &mut worktree.checkpoint;
        checkpoint.number = checkpoints::insert_numbered(tx, checkpoint);
    }
    // A record that comes back replaces what an earlier move of it left.
    crate::removed_operations::finish(tx, &removed.space_id)?;
    super::records::record(tx, &removed);
    if let Some(ticket) = ticket {
        crate::removed_operations::claiming(tx, &removed.space_id, ticket);
    }
    Ok(kept)
}
