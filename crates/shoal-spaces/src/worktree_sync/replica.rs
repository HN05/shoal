//! A replica's side: it sends its saves to the home and takes what the
//! home answers, holding back a file whose save it has yet to send.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::file_sync::{SentChange, SentOutcome, SyncAnswer, SyncRequest, Version};
use shoal_protocol::model::Access;

use super::decide::{self, Leaving, Outcome, Synced, Taking};
use super::files::{self, Contents};
use super::holding;
use super::kept::{self, Lost};
use super::records::{self, Content, StoredReplicaSync};
use crate::{Spaces, daemon::Daemon};

/// What one round of a replica found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Round {
    /// The home's sequence number the replica took every change up to.
    pub(crate) seen: Version,
    /// The files whose saves the home set aside, which this replica keeps.
    pub(crate) set_aside: Vec<String>,
}

impl Spaces {
    /// Sends the saves of this machine's replica of `worktree` to its home,
    /// and takes the home's answer. A read-only replica keeps its saves
    /// aside instead and takes the home's files back.
    pub(crate) async fn sync_replica(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        (path, home): (&Path, &MemberId),
    ) -> Result<Round> {
        let _syncing = self.syncing.hold(worktree).await;
        let (mut synced, starting) = self.replica_sync(worktree, path).await?;
        let scan = crate::git::synced_files::scan(path).await?;
        let changed = files::changed(path, &synced.tree, &scan).await?;
        let (set_aside, changed) = decide::set_aside_before(&synced.set_aside, changed);
        // Waits learn of saves still kept aside, without another ref or alert.
        self.syncing.report_set_aside(worktree, &set_aside);
        synced.set_aside = set_aside;
        let refused = match (starting, decide::leaving(self.writes_here(worktree))) {
            (Starting::MadeBeforeSync, _) => Some(Lost::MadeBeforeSync),
            (Starting::Synced, Leaving::Send) => None,
            (Starting::Synced, Leaving::Refuse) => Some(Lost::ReadOnly),
        };
        let sending = match refused {
            None => changed,
            Some(lost) => {
                let refusing = (worktree, path, lost);
                self.refuse_saves(daemon, refusing, &mut synced, &changed)
                    .await?;
                Contents::new()
            }
        };
        let full = starting == Starting::MadeBeforeSync;
        let request = request(path, &synced, &sending, full).await?;
        let answer = self.send_round(daemon, (worktree, home), &request).await?;
        self.take_answer(daemon, (worktree, path), synced, &sending, answer)
            .await
    }

    fn writes_here(&self, worktree: &WorktreeId) -> bool {
        let accessors = crate::accesses::records::accessors(&self.store.state(), worktree);
        accessors
            .iter()
            .any(|access| access.access == Access::Write)
    }

    /// The replica's record of how far it took its home's files. Until its
    /// first round, it is the snapshot the replica was made from.
    pub(super) async fn replica_sync(
        &self,
        worktree: &WorktreeId,
        path: &Path,
    ) -> Result<(StoredReplicaSync, Starting)> {
        let state = self.store.state();
        if let Some(synced) = records::replica(&state, worktree) {
            return Ok((synced, Starting::Synced));
        }
        let made = crate::replicas::records::replica(&state, worktree)
            .with_context(|| format!("worktree {worktree} has no replica here"))?;
        let tree = crate::git::synced_files::tree_of(path, &made.files).await?;
        let starting = match made.synced {
            Some(_) => Starting::Synced,
            None => Starting::MadeBeforeSync,
        };
        let base = made.synced.unwrap_or_default();
        Ok((StoredReplicaSync::made_from(worktree, base, tree), starting))
    }

    /// Keeps `refused` aside and writes the files the replica last took
    /// back over them. Records the saves a blocked path left in place, so
    /// a later round keeps and tells them once, and holds their files back
    /// for the home's content to replace once the path clears.
    async fn refuse_saves(
        &self,
        daemon: &dyn Daemon,
        (worktree, path, lost): (&WorktreeId, &Path, Lost),
        synced: &mut StoredReplicaSync,
        refused: &Contents,
    ) -> Result<()> {
        if refused.is_empty() {
            return Ok(());
        }
        let kept = kept::keep_aside(path, synced, refused).await?;
        self.syncing.report_set_aside(worktree, refused);
        // Told before the replica's own files replace the saves.
        (self.tell_kept(daemon, worktree, &kept, lost)).await?;
        let back = files::at(path, &synced.tree, refused.keys()).await?;
        let saved = |file: &str| vec![refused[file].clone()];
        let wrote = files::write(path, &synced.tree, &back, saved).await?;
        let set_aside = std::mem::take(&mut synced.set_aside);
        synced.set_aside = decide::still_set_aside(set_aside, refused, &wrote);
        (synced.held_back).extend(synced.set_aside.keys().cloned());
        self.record_replica_sync(path, synced.clone()).await
    }

    async fn take_answer(
        &self,
        daemon: &dyn Daemon,
        (worktree, path): (&WorktreeId, &Path),
        mut synced: StoredReplicaSync,
        sending: &Contents,
        answer: SyncAnswer,
    ) -> Result<Round> {
        let arrived = arrived(path, &answer).await?;
        let lost: Contents = (arrived.outcomes.iter())
            .filter(|(_, outcome)| matches!(outcome, Outcome::SetAside(_)))
            .filter_map(|(file, _)| Some((file.clone(), sending.get(file)?.clone())))
            .collect();
        if !lost.is_empty() {
            // Kept and told before the home's files replace the saves.
            let kept = kept::keep_aside(path, &synced, &lost).await?;
            self.syncing.report_set_aside(worktree, &lost);
            (self.tell_kept(daemon, worktree, &kept, Lost::HomeChanged)).await?;
        }
        let taken = self.taken(path, &synced, sending, &arrived).await?;
        let wrote = taken.recorded.keys().cloned().collect();
        let set_aside = std::mem::take(&mut synced.set_aside);
        synced.set_aside = decide::still_set_aside(set_aside, &lost, &wrote);
        for (file, incoming) in &taken.recorded {
            synced.take(file, incoming);
        }
        synced.tree = files::with(path, &synced.tree, &taken.contents()).await?;
        synced.held_back.extend(taken.held_back);
        synced.seen = answer.seq;
        self.record_replica_sync(path, synced).await?;
        Ok(Round {
            seen: answer.seq,
            set_aside: lost.into_keys().collect(),
        })
    }

    /// Takes each file the answer names: records the replica's own applied
    /// contents, and writes the home's files where the replica's disk still
    /// holds what it took or sent, holding back the rest.
    async fn taken(
        &self,
        path: &Path,
        synced: &StoredReplicaSync,
        sending: &Contents,
        arrived: &Arrived,
    ) -> Result<Taken> {
        let named: BTreeSet<&String> = (arrived.outcomes.keys())
            .chain(arrived.updates.keys())
            .collect();
        let mut taken = Taken::default();
        let mut writing = BTreeMap::new();
        for file in named {
            let sent = sending.get(file);
            let outcome = arrived.outcomes.get(file);
            match decide::taking(sent, outcome, arrived.updates.get(file)) {
                Some(Taking::Record(incoming)) => {
                    taken.recorded.insert(file.clone(), incoming);
                }
                Some(Taking::Write(incoming)) => {
                    writing.insert(file.clone(), incoming);
                }
                None => {}
            }
        }
        let contents: Contents = (writing.iter())
            .map(|(file, incoming)| (file.clone(), incoming.content.clone()))
            .collect();
        let last = files::at(path, &synced.tree, contents.keys()).await?;
        let tree = files::with(path, &synced.tree, &contents).await?;
        let replaceable = |file: &str| {
            let set_aside = synced.set_aside.get(file);
            decide::replaceable(&last[file], sending.get(file), set_aside)
        };
        let written = files::write(path, &tree, &contents, replaceable).await?;
        for (file, incoming) in writing {
            if written.contains(&file) {
                taken.recorded.insert(file, incoming);
            } else {
                taken.held_back.insert(file);
            }
        }
        Ok(taken)
    }

    pub(super) async fn record_replica_sync(
        &self,
        path: &Path,
        synced: StoredReplicaSync,
    ) -> Result<()> {
        let worktree = &synced.worktree_id;
        let before = records::replica(&self.store.state(), worktree).map(|synced| synced.tree);
        let record = (worktree, holding::Record::Replica);
        holding::hold(path, record, &synced.tree, before.as_deref()).await?;
        (self.store)
            .write(move |tx| {
                records::record_replica(tx, synced);
                Ok(())
            })
            .await
    }
}

#[derive(Default)]
struct Taken {
    /// The files the replica's record takes, as each holds it now or as
    /// the home applied the replica's own content.
    recorded: BTreeMap<String, Synced<Content>>,
    held_back: BTreeSet<String>,
}

impl Taken {
    fn contents(&self) -> Contents {
        (self.recorded.iter())
            .map(|(file, incoming)| (file.clone(), incoming.content.clone()))
            .collect()
    }
}

/// An answer's files, stored in this replica's repository.
struct Arrived {
    outcomes: BTreeMap<String, Outcome<Content>>,
    updates: BTreeMap<String, Synced<Content>>,
}

async fn arrived(path: &Path, answer: &SyncAnswer) -> Result<Arrived> {
    let set_aside = (answer.outcomes.iter()).filter_map(|outcome| match outcome {
        SentOutcome::SetAside { file } => Some(file),
        SentOutcome::Applied { .. } => None,
    });
    let sent: Vec<_> = (set_aside.chain(&answer.updates))
        .map(|file| file.content.as_ref())
        .collect();
    let mut contents = files::store(path, &sent).await?.into_iter();
    let mut next = || {
        contents
            .next()
            .context("a file that arrived was not stored")
    };
    let mut outcomes = BTreeMap::new();
    for outcome in &answer.outcomes {
        let taken = match outcome {
            SentOutcome::Applied { version, .. } => Outcome::Applied(*version),
            SentOutcome::SetAside { file } => Outcome::SetAside(Synced {
                content: next()?,
                version: file.version,
            }),
        };
        outcomes.insert(outcome.path().to_owned(), taken);
    }
    let mut updates = BTreeMap::new();
    for file in &answer.updates {
        let version = file.version;
        updates.insert(
            file.path.clone(),
            Synced {
                content: next()?,
                version,
            },
        );
    }
    Ok(Arrived { outcomes, updates })
}

/// How a replica's round starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Starting {
    /// From the replica's sync record, or the version of the home's files
    /// it was made from.
    Synced,
    /// From a snapshot that names no version of the home's files, so the
    /// replica keeps every save aside and takes all of the home's files,
    /// deleting those the home lacks.
    MadeBeforeSync,
}

/// A full request asks for each file the replica holds again, so the
/// home's answer deletes those it lacks.
async fn request(
    path: &Path,
    synced: &StoredReplicaSync,
    sending: &Contents,
    full: bool,
) -> Result<SyncRequest> {
    let mut bytes = files::bytes_of(path, sending).await?;
    let changes = (sending.keys())
        .map(|file| SentChange {
            path: file.clone(),
            based_on: synced.version_of(file),
            content: bytes.remove(file).flatten(),
        })
        .collect();
    let mut held_back = synced.held_back.clone();
    if full {
        held_back.extend(files::paths(path, &synced.tree).await?);
    }
    Ok(SyncRequest {
        seen: synced.seen,
        held_back: held_back.into_iter().collect(),
        changes,
        full,
    })
}
