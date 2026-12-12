//! What a machine's callers see of the hub's directory.
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::Question;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    Member,
    directory::{Directory, HubView, Listed},
    link::{Call, Reply},
};

use super::membership;
use crate::{Hub, daemon::Daemon};

impl Hub {
    /// The other machines' spaces for which `caller` answers yes to
    /// `question`; none on a machine that is not the hub and joined none.
    pub async fn hub_view(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Option<HubView>> {
        let Some((machine, mut directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        directory.spaces.retain(|listed| listed.machine != machine);
        // Callers list live spaces; only routing reads where removed ones'
        // records and files are kept.
        directory.kept.clear();
        if let Some(reached) = self.reached_here(daemon, caller, question).await? {
            within_reach(&mut directory, &reached);
        }
        let records = self.records.clone();
        let mut below_elsewhere = (self.store)
            .read(move |db| records.spaces().below_elsewhere(db))
            .await?;
        // A scoped caller sees those below the other machines' spaces it sees.
        below_elsewhere.retain(|(_, parent)| {
            (directory.spaces.iter()).any(|listed| &listed.space.id == parent)
        });
        Ok(Some(HubView {
            machine,
            directory,
            below_elsewhere,
        }))
    }

    /// The spaces of `view`, on machines or in the hub's pool, for which
    /// `caller` answers yes to `question`.
    pub async fn answered_in(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        view: &HubView,
        question: Question,
    ) -> Result<HashSet<SpaceId>> {
        let reached = self.reached_here(daemon, caller, question).await?;
        Ok(reached_in(&view.directory, reached.as_ref()))
    }

    /// This machine's spaces through which `caller` answers yes to
    /// `question` for the other machines' spaces below them: those below the
    /// space whose subtree it takes for the question, with those an approval
    /// of its command let it take; none where it takes every space.
    async fn reached_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Option<HashSet<SpaceId>>> {
        let Some(root) = daemon.scopes().reach_root(caller, question).await? else {
            return Ok(None);
        };
        let reached = daemon.spaces().spaces_within(Some(&root)).await?;
        let mut reached: HashSet<SpaceId> = reached.into_iter().map(|space| space.id).collect();
        // The spaces an approval of its command let it take, wherever they
        // run, with this machine's below them, through which the other
        // machines' below those are reached.
        for granted in caller.granted_roots(question) {
            reached.insert(granted.clone());
            let below = daemon.spaces().spaces_within(Some(granted)).await?;
            reached.extend(below.into_iter().map(|space| space.id));
        }
        Ok(Some(reached))
    }

    /// The other machines that run a space `caller` sees, which keep what
    /// it does there; none on a machine that is not the hub and joined
    /// none.
    pub async fn machines_seen(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Vec<Member>> {
        let Some(view) = self.hub_view(daemon, caller, Question::Control).await? else {
            return Ok(Vec::new());
        };
        let directory = &view.directory;
        let running: HashSet<&MemberId> = (directory.spaces.iter())
            .map(|listed| &listed.machine)
            .collect();
        Ok((directory.machines.iter())
            .filter(|machine| running.contains(&machine.id))
            .cloned()
            .collect())
    }

    /// The other machines' repositories, with the hub's machines and this
    /// machine's ID there, without any space; none on a machine that is
    /// not the hub and joined none.
    pub async fn repositories_view(&self, daemon: &dyn Daemon) -> Result<Option<HubView>> {
        let (machine, mut directory) = if self.is_hub(daemon) {
            let machine = self.own_member().await?;
            (machine, self.local_repositories(daemon).await?)
        } else {
            let Some(joined) = membership::load(&self.store.state()) else {
                return Ok(None);
            };
            match self.through_hub(Call::Repositories).await? {
                Reply::Directory(directory) => (joined.membership.member, directory),
                reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
            }
        };
        directory
            .repositories
            .retain(|listed| listed.machine != machine);
        Ok(Some(HubView {
            machine,
            directory,
            below_elsewhere: Vec::new(),
        }))
    }

    /// [`Self::hub_directory`], once a member's link is no longer opening
    /// for the first time, for a reader that refuses without the hub's
    /// answer.
    pub(super) async fn opened_hub_directory(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Option<(MemberId, Directory)>> {
        if !self.is_hub(daemon) {
            self.member.opened_or_failed().await;
        }
        self.hub_directory(daemon).await
    }

    /// This machine's ID at the hub and the hub's directory, none on a
    /// machine that is not the hub and joined none.
    pub(super) async fn hub_directory(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<Option<(MemberId, Directory)>> {
        if self.is_hub(daemon) {
            let machine = self.own_member().await?;
            return Ok(Some((machine, self.local_directory(daemon).await?)));
        }
        let Some(joined) = membership::load(&self.store.state()) else {
            return Ok(None);
        };
        let directory = match self.through_hub(Call::Directory).await? {
            Reply::Directory(directory) => directory,
            reply => return Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        };
        self.remember_tree(&joined.membership.member, &directory)
            .await;
        Ok(Some((joined.membership.member, directory)))
    }
}

/// Keep of `directory` the spaces that are one of `reached` or below one,
/// on machines or in the hub's pool, the conflicts over the IDs of those
/// and of `reached`, and the claims of `reached`, which the directory
/// places in no tree yet.
fn within_reach(directory: &mut Directory, reached: &HashSet<SpaceId>) {
    let below = Below::of(directory, reached);
    let (spaces, pooled): (Vec<bool>, Vec<bool>) = (
        directory
            .spaces
            .iter()
            .map(|listed| below.reaches(listed))
            .collect(),
        directory
            .pooled
            .iter()
            .map(|listed| below.reaches(listed))
            .collect(),
    );
    retain_by(&mut directory.spaces, spaces);
    retain_by(&mut directory.pooled, pooled);
    let kept: HashSet<&SpaceId> = (directory.spaces.iter())
        .chain(&directory.pooled)
        .map(|listed| &listed.space.id)
        .chain(reached)
        .collect();
    (directory.conflicts).retain(|conflict| kept.contains(&conflict.space));
    (directory.claimed).retain(|claimed| reached.contains(&claimed.space));
}

/// The spaces of `directory`, on machines or in the hub's pool, that are one
/// of `reached` or lie below one; every one where `reached` is none, for a
/// caller that takes every space.
fn reached_in(directory: &Directory, reached: Option<&HashSet<SpaceId>>) -> HashSet<SpaceId> {
    let below = reached.map(|reached| Below::of(directory, reached));
    (directory.spaces.iter())
        .chain(&directory.pooled)
        .filter(|listed| below.as_ref().is_none_or(|below| below.reaches(listed)))
        .map(|listed| listed.space.id.clone())
        .collect()
}

/// Keep the entries of `listed` whose flag in `kept` is set.
fn retain_by(listed: &mut Vec<Listed>, kept: Vec<bool>) {
    let mut kept = kept.into_iter();
    listed.retain(|_| kept.next().unwrap_or(false));
}

/// Which spaces lie below one of `reached`, through the spaces above them
/// on any machine or in the hub's pool.
struct Below<'a> {
    parents: HashMap<SpaceId, Option<SpaceId>>,
    reached: &'a HashSet<SpaceId>,
}

impl<'a> Below<'a> {
    fn of(directory: &Directory, reached: &'a HashSet<SpaceId>) -> Self {
        let parents = (directory.tree_spaces())
            .map(|listed| (listed.space.id.clone(), listed.space.parent.clone()))
            .collect();
        Self { parents, reached }
    }

    /// Whether `listed` is one of the reached spaces or lies below one.
    fn reaches(&self, listed: &Listed) -> bool {
        if self.reached.contains(&listed.space.id) {
            return true;
        }
        let mut above = listed.space.parent.as_ref();
        // A tree has no more levels than spaces, which bounds a cycle.
        for _ in 0..=self.parents.len() {
            match above {
                Some(id) if self.reached.contains(id) => return true,
                Some(id) => above = self.parents.get(id).and_then(Option::as_ref),
                None => return false,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests;
