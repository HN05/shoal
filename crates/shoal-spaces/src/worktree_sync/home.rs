//! The home's side: it orders its own saves and the changes replicas send,
//! and answers each round with what the replica lacks.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::file_sync::{SentFile, SentOutcome, SyncAnswer, SyncRequest};

use super::decide::{self, Change, Outcome, Received, Synced, Taken};
use super::files::{self, Contents};
use super::records::{self, Content, StoredHome};
use super::{Copy, holding, synced_copy};
use crate::Spaces;
use crate::replicas::records as replicas;

/// The order of a worktree's changes once the home took its own saves.
pub(super) struct Ordered {
    pub(super) home: StoredHome,
    /// Whether the home's own saves made a change set.
    pub(super) advanced: bool,
}

impl Spaces {
    /// Takes the home's saves of `worktree` since its last scan as one
    /// change set. The order starts here when the home has none yet. A
    /// caller holds the worktree's sync.
    pub(super) async fn order_own_saves(
        &self,
        worktree: &WorktreeId,
        path: &Path,
    ) -> Result<Ordered> {
        let scan = crate::git::synced_files::scan(path).await?;
        let Some(mut home) = records::home(&self.store.state(), worktree) else {
            let home = StoredHome {
                worktree_id: worktree.clone(),
                seq: 0,
                tree: scan.tree,
                versions: BTreeMap::new(),
                taken: BTreeMap::new(),
            };
            self.record_home(path, home.clone()).await?;
            let advanced = false;
            return Ok(Ordered { home, advanced });
        };
        let changed = files::changed(path, &home.tree, &scan).await?;
        let paths: BTreeSet<String> = changed.keys().cloned().collect();
        let Some(version) = decide::own_change_set(home.seq, &paths) else {
            let advanced = false;
            return Ok(Ordered { home, advanced });
        };
        home.tree = files::with(path, &home.tree, &changed).await?;
        home.seq = version;
        (home.versions).extend(paths.into_iter().map(|file| (file, version)));
        self.record_home(path, home.clone()).await?;
        let advanced = true;
        Ok(Ordered { home, advanced })
    }

    /// The home's order of `worktree`'s changes, with its own saves until
    /// now, for a replica made from its files now.
    pub(crate) async fn order_for_replica(
        &self,
        worktree: &WorktreeId,
        path: &Path,
    ) -> Result<StoredHome> {
        let _syncing = self.syncing.hold(worktree).await;
        let ordered = self.order_own_saves(worktree, path).await?;
        if ordered.advanced {
            self.syncing.announce(worktree, None);
        }
        Ok(ordered.home)
    }

    /// Answers a round of `from`'s replica of `worktree`: orders its changes
    /// after the home's own saves, writes those that apply, and sends back
    /// each outcome with every file the replica lacks.
    pub async fn receive_sync_round(
        &self,
        worktree: &WorktreeId,
        from: &MemberId,
        request: SyncRequest,
    ) -> Result<SyncAnswer> {
        let copy = synced_copy(&self.store.state(), worktree)?;
        ensure!(
            copy.copy == Copy::Home,
            "worktree {worktree} is a replica here; its home orders its changes"
        );
        ensure!(
            replicas::machines_with(&self.store.state(), worktree).contains(from),
            "machine {from} has no replica of worktree {worktree} here"
        );
        let _syncing = self.syncing.hold(worktree).await;
        let path = copy.path.as_path();
        let ordered = self.order_own_saves(worktree, path).await?;
        let changes = stored_changes(path, &request).await?;
        let seq = ordered.home.seq;
        let (home, outcomes) = (self.apply_changes(path, ordered.home, from, &changes)).await?;
        if ordered.advanced || home.seq > seq {
            self.syncing.announce(worktree, Some(from));
        }
        answer(path, &home, &request, outcomes).await
    }

    async fn apply_changes(
        &self,
        path: &Path,
        mut home: StoredHome,
        from: &MemberId,
        changes: &BTreeMap<String, Change<Content>>,
    ) -> Result<(StoredHome, BTreeMap<String, Outcome<Content>>)> {
        let current = files::at(path, &home.tree, changes.keys()).await?;
        let mut taken = home.taken.get(from).cloned().unwrap_or_default();
        let now = |file: &str| Synced {
            content: current.get(file).cloned().flatten(),
            version: home.version_of(file),
        };
        let received = decide::received(home.seq, now, &taken, changes);
        let received = write_applied(path, &home, received, &current).await?;
        if received.applied.is_empty() {
            return Ok((home, received.outcomes));
        }
        let applied: Contents = received.applied.clone();
        home.tree = files::with(path, &home.tree, &applied).await?;
        for file in applied.keys() {
            home.versions.insert(file.clone(), received.seq);
            let change = changes[file].clone();
            let version = received.seq;
            taken.insert(file.clone(), Taken { change, version });
        }
        home.seq = received.seq;
        home.taken.insert(from.clone(), taken);
        self.record_home(path, home.clone()).await?;
        Ok((home, received.outcomes))
    }

    async fn record_home(&self, path: &Path, home: StoredHome) -> Result<()> {
        let before = records::home(&self.store.state(), &home.worktree_id).map(|home| home.tree);
        let record = (&home.worktree_id, holding::Record::Home);
        holding::hold(path, record, &home.tree, before.as_deref()).await?;
        (self.store)
            .write(move |tx| {
                records::record_home(tx, home);
                Ok(())
            })
            .await
    }
}

/// Writes the files `received` applies where the home's disk still holds
/// what it recorded, and answers the round as the writes went.
async fn write_applied(
    path: &Path,
    home: &StoredHome,
    received: Received<Content>,
    recorded: &Contents,
) -> Result<Received<Content>> {
    let now = |file: &str| Synced {
        content: recorded.get(file).cloned().flatten(),
        version: home.version_of(file),
    };
    if received.applied.is_empty() {
        return Ok(received);
    }
    let applying = &received.applied;
    let tree = files::with(path, &home.tree, applying).await?;
    // Written before the record, so a crash between leaves the files as
    // the home's own saves, which its next scan orders.
    let replaceable = |file: &str| vec![now(file).content];
    let written = files::write(path, &tree, applying, replaceable).await?;
    let unwritten = (applying.keys())
        .filter(|file| !written.contains(*file))
        .cloned()
        .collect();
    Ok(decide::written(received, home.seq, &unwritten, now))
}

async fn stored_changes(
    path: &Path,
    request: &SyncRequest,
) -> Result<BTreeMap<String, Change<Content>>> {
    let sent: Vec<_> = (request.changes.iter())
        .map(|sent| sent.content.as_ref())
        .collect();
    let contents = files::store(path, &sent).await?;
    Ok((request.changes.iter().zip(contents))
        .map(|(sent, content)| {
            let based_on = sent.based_on;
            (sent.path.clone(), Change { content, based_on })
        })
        .collect())
}

async fn answer(
    path: &Path,
    home: &StoredHome,
    request: &SyncRequest,
    outcomes: BTreeMap<String, Outcome<Content>>,
) -> Result<SyncAnswer> {
    let mut asked: BTreeSet<String> = request.held_back.iter().cloned().collect();
    if request.full {
        asked.extend(files::paths(path, &home.tree).await?);
    }
    let updated = decide::updates(&home.versions, request.seen, &asked);
    let contents = files::at(path, &home.tree, &updated).await?;
    let updating = (contents.into_iter())
        .map(|(file, content)| {
            let version = home.version_of(&file);
            (file, content, version)
        })
        .collect();
    let updates = files::sent_files(path, updating).await?;
    let current = (outcomes.iter())
        .filter_map(|(file, outcome)| match outcome {
            Outcome::SetAside(current) => {
                Some((file.clone(), current.content.clone(), current.version))
            }
            Outcome::Applied(_) => None,
        })
        .collect();
    let mut current: BTreeMap<String, SentFile> = (files::sent_files(path, current).await?)
        .into_iter()
        .map(|file| (file.path.clone(), file))
        .collect();
    let mut sent = Vec::new();
    for (file, outcome) in outcomes {
        sent.push(match outcome {
            Outcome::Applied(version) => SentOutcome::Applied {
                path: file,
                version,
            },
            Outcome::SetAside(_) => SentOutcome::SetAside {
                file: current
                    .remove(&file)
                    .context("a file set aside was not read")?,
            },
        });
    }
    Ok(SyncAnswer {
        seq: home.seq,
        outcomes: sent,
        updates,
    })
}
