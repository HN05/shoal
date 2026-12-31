//! Waiting until the saves on this machine's copy of a worktree are at
//! another copy. The destination acknowledges each wait itself, so a wait
//! ends with what that copy took, and later saves never extend it.
use std::collections::BTreeSet;
use std::future::Future;
use std::path::Path;

use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::file_sync::{SyncAcked, Version};
use shoal_protocol::protocol::{Body, Operation, SpaceMethod};

use super::files::{self, Contents};
use super::{Copy, records, retries, synced_copy};
use crate::{Spaces, daemon::Daemon};

/// What a wait found once its saves reached the destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrived {
    /// The home's sequence number the destination took every change up to.
    pub seq: Version,
    /// The saved files whose saves lost to the home's and were kept aside.
    pub set_aside: BTreeSet<String>,
    /// The files the destination has yet to take, since its own saves of
    /// them have yet to reach the home.
    pub not_applied: BTreeSet<String>,
}

impl Spaces {
    /// Waits until each save on this machine's copy of `worktree` before
    /// the call is at the copy on `destination`. Retries while either copy
    /// cannot reach the home.
    pub async fn await_saved(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        destination: &MemberId,
    ) -> Result<Arrived> {
        let this = super::this_machine(daemon).await?;
        let copy = synced_copy(&self.store.state(), worktree)?;
        let (seq, set_aside) = match &copy.copy {
            Copy::Home => (
                self.order_saves_now(worktree, &copy.path).await?,
                BTreeSet::new(),
            ),
            Copy::Replica { home } => {
                let sent = self.send_saves_now(daemon, worktree, (&copy.path, home));
                let (seq, set_aside) = sent.await?;
                if home == destination {
                    let not_applied = BTreeSet::new();
                    return Ok(Arrived {
                        seq,
                        set_aside,
                        not_applied,
                    });
                }
                (seq, set_aside)
            }
        };
        if *destination == this {
            let not_applied = BTreeSet::new();
            return Ok(Arrived {
                seq,
                set_aside,
                not_applied,
            });
        }
        let acked = retrying(self, worktree, || {
            ask_ack(daemon, worktree, destination, seq)
        })
        .await?;
        Ok(Arrived {
            seq,
            set_aside,
            not_applied: acked.not_applied.into_iter().collect(),
        })
    }

    async fn order_saves_now(&self, worktree: &WorktreeId, path: &Path) -> Result<Version> {
        let _syncing = self.syncing.hold(worktree).await;
        let ordered = self.order_own_saves(worktree, path).await?;
        if ordered.advanced {
            self.syncing.announce(worktree, None);
        }
        Ok(ordered.home.seq)
    }

    /// Sends the replica's saves until the home answers. A round already
    /// running may send them first, so the saves set aside are those any
    /// round set aside since the call.
    async fn send_saves_now(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        (path, home): (&Path, &MemberId),
    ) -> Result<(Version, BTreeSet<String>)> {
        let listening = self.syncing.listen(worktree);
        let saved = self.unsent_saves(worktree, path).await?;
        let round = retrying(self, worktree, || {
            self.sync_replica(daemon, worktree, (path, home))
        });
        let seq = round.await?.seen;
        let set_aside = (listening.set_aside().into_iter())
            .filter(|(file, content)| saved.get(file) == Some(content))
            .map(|(file, _)| file)
            .collect();
        Ok((seq, set_aside))
    }

    async fn unsent_saves(&self, worktree: &WorktreeId, path: &Path) -> Result<Contents> {
        let (synced, _) = self.replica_sync(worktree, path).await?;
        let scan = crate::git::synced_files::scan(path).await?;
        files::changed(path, &synced.tree, &scan).await
    }

    /// Acknowledges a wait once this machine's copy of `worktree` took the
    /// home's changes up to `seq`, naming the files it held back from them.
    pub async fn acknowledge_synced(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        seq: Version,
    ) -> Result<SyncAcked> {
        let copy = synced_copy(&self.store.state(), worktree)?;
        let Copy::Replica { home } = &copy.copy else {
            let home = records::home(&self.store.state(), worktree);
            let seen = home.map_or(0, |home| home.seq);
            ensure!(
                seen >= seq,
                "the home of worktree {worktree} has ordered changes up to {seen} only"
            );
            return Ok(SyncAcked {
                seen,
                not_applied: Vec::new(),
            });
        };
        let (synced, _) = self.replica_sync(worktree, &copy.path).await?;
        let synced = match synced.seen >= seq {
            true => synced,
            false => {
                self.sync_replica(daemon, worktree, (&copy.path, home))
                    .await?;
                self.replica_sync(worktree, &copy.path).await?.0
            }
        };
        ensure!(
            synced.seen >= seq,
            "the replica of worktree {worktree} took its home's changes up to {} only",
            synced.seen
        );
        let version_of = |file: &str| synced.version_of(file);
        let not_applied = super::decide::not_applied(&synced.held_back, version_of, seq);
        Ok(SyncAcked {
            seen: synced.seen,
            not_applied: not_applied.into_iter().collect(),
        })
    }
}

/// Tries `attempt` until it succeeds, while this machine has the copy.
async fn retrying<T, Fut>(
    spaces: &Spaces,
    worktree: &WorktreeId,
    mut attempt: impl FnMut() -> Fut,
) -> Result<T>
where
    Fut: Future<Output = Result<T>>,
{
    let mut delays = shoal_retry::Delays::new(retries());
    loop {
        let error = match attempt().await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        synced_copy(&spaces.store.state(), worktree)?;
        crate::log!("a wait for the saves of worktree {worktree} tries again: {error:#}");
        tokio::time::sleep(delays.take()).await;
    }
}

async fn ask_ack(
    daemon: &dyn Daemon,
    worktree: &WorktreeId,
    destination: &MemberId,
    seq: Version,
) -> Result<SyncAcked> {
    let machine = crate::replicas::joined_machine(daemon, destination).await?;
    let awaited = SpaceMethod::AwaitSynced {
        worktree: worktree.clone(),
        seq,
    };
    let asked = daemon
        .relay()
        .ask_machine(&machine, Operation::Space(awaited), Caller::root());
    match asked.await? {
        Body::SyncAcked(acked) => Ok(acked),
        body => Err(body.unexpected("SyncAcked")),
    }
}
