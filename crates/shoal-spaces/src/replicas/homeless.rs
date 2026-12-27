//! The end of a replica whose worktree went from its home.
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::worktrees::WorktreeNumbering;
use shoal_protocol::removal::WorktreeGoes;
use shoal_store::{State, Write};

use super::records::{self, StoredReplica};
use crate::{Spaces, daemon::Daemon};

/// What the spaces with access to a replica know of its home's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HomeGone {
    Untold,
    /// The replica could not go, and they were told why it stays.
    ToldItStays,
    /// The space that works there was asked to leave it. Should that fail,
    /// the space hears of it, and the replica stays while a space works there.
    AskedToLeave,
}

/// Marks each replica here as the hub's answer lists it. One the answer says
/// nothing of stays as it was.
pub(crate) fn mark(tx: &Write<'_>, numbering: &WorktreeNumbering) {
    for replica in records::all(&tx.state()) {
        let home_gone = marked(&replica, numbering);
        if home_gone != replica.home_gone {
            records::record_replica(
                tx,
                StoredReplica {
                    home_gone,
                    ..replica
                },
            );
        }
    }
}

fn marked(replica: &StoredReplica, numbering: &WorktreeNumbering) -> Option<HomeGone> {
    let worktree = &replica.worktree_id;
    if numbering.homeless.contains(worktree) {
        return Some(replica.home_gone.unwrap_or(HomeGone::Untold));
    }
    let has_home = (numbering.numbers.iter()).any(|numbered| numbered.worktree == *worktree);
    replica.home_gone.filter(|_| !has_home)
}

/// The replicas to end, but for one whose working space is leaving it or
/// failed to: each attempt stops its agent.
fn to_end(state: &State) -> Result<Vec<StoredReplica>> {
    let mut ending = Vec::new();
    for replica in records::all(state) {
        let Some(home_gone) = replica.home_gone else {
            continue;
        };
        let worker = shoal_store::spaces::working_in(state, &replica.worktree_id).next();
        let stays = match worker {
            Some(worker) => {
                home_gone == HomeGone::AskedToLeave
                    || crate::conversions::pending::conversion(state, &worker.id)?.is_some()
            }
            None => false,
        };
        if !stays {
            ending.push(replica);
        }
    }
    Ok(ending)
}

impl Spaces {
    /// Removes each replica whose home lost the worktree, as a removal for
    /// every space does. One that holds work of its own stays with its accesses
    /// until a later pass.
    pub async fn end_homeless_replicas(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut failed = Vec::new();
        for replica in to_end(&self.store.state())? {
            let worktree = &replica.worktree_id;
            let removal = self.remove_worktree_for_all(daemon, worktree, None).await;
            let recorded = match (removal, replica.home_gone) {
                (Ok(WorktreeGoes::Now), _) | (Err(_), Some(HomeGone::ToldItStays)) => Ok(()),
                (Ok(WorktreeGoes::AfterTurn | WorktreeGoes::Shortly), _) => {
                    self.record_asked_to_leave(worktree).await
                }
                (Err(error), _) => self.tell_replica_stays(daemon, worktree, &error).await,
            };
            if let Err(error) = recorded {
                failed.push(format!("worktree {worktree}: {error:#}"));
            }
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }

    async fn record_asked_to_leave(&self, worktree: &WorktreeId) -> Result<()> {
        let worktree = worktree.clone();
        (self.store)
            .write(move |tx| {
                if let Some(replica) = records::replica(&tx.state(), &worktree) {
                    let home_gone = Some(HomeGone::AskedToLeave);
                    records::record_replica(
                        tx,
                        StoredReplica {
                            home_gone,
                            ..replica
                        },
                    );
                }
                Ok(())
            })
            .await
    }

    async fn tell_replica_stays(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        why: &anyhow::Error,
    ) -> Result<()> {
        let (worktree, why) = (worktree.clone(), format!("{why:#}"));
        let records = self.records.clone();
        let told = (self.store)
            .write(move |tx| {
                let Some(replica) = records::replica(&tx.state(), &worktree) else {
                    return Ok(crate::follow_ups::FollowUps::default());
                };
                let told =
                    crate::accesses::records::tell_of_kept_replica(tx, &*records, &worktree, &why)?;
                records::record_replica(
                    tx,
                    StoredReplica {
                        home_gone: Some(HomeGone::ToldItStays),
                        ..replica
                    },
                );
                Ok(told)
            })
            .await?;
        self.follow_up(daemon, told).await
    }
}

#[cfg(test)]
mod tests;
