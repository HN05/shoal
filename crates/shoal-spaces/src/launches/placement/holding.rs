//! The machines a placed start prefers for the worktrees it reads or
//! writes, as this machine knows them: each worktree's home, this machine
//! for a replica of it, and for a home here, the machines with a replica.
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::{member_ids::MemberId, worktree_ids::WorktreeId};
use shoal_protocol::launches::Launch;
use shoal_protocol::model::{Access, WorktreeSelector};
use shoal_protocol::placement::snapshot::{HeldCopy, Holding};
use shoal_protocol::space_names::SpaceSelector;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::replicas::{Elsewhere, Whereabouts, joined_machine, records as replicas};
use crate::scope::Caller;

impl Spaces {
    /// A worktree this machine cannot locate, or one the caller may not
    /// read, ranks no machine; the machine the start goes to refuses it.
    pub(super) async fn holding(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
        this: &MemberId,
    ) -> Vec<Holding> {
        let mut holding = Vec::new();
        let worktrees = launch.read_worktrees.iter().chain(&launch.write);
        for worktree in worktrees {
            holding.extend(self.holding_worktree(daemon, worktree, caller, this).await);
        }
        for space in &launch.reads {
            holding.extend(self.holding_space(daemon, space, caller, this).await);
        }
        holding
    }

    async fn holding_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
        caller: &Caller,
        this: &MemberId,
    ) -> Vec<Holding> {
        match self.locate_worktree(daemon, selector).await {
            Ok(whereabouts) => {
                let located = (selector, whereabouts);
                self.holding_located(daemon, located, caller, this).await
            }
            Err(_) => Vec::new(),
        }
    }

    /// Only a caller that may read the worktree learns where it is, so a
    /// start that writes it ranks machines by read access too.
    async fn holding_located(
        &self,
        daemon: &dyn Daemon,
        (selector, whereabouts): (&WorktreeSelector, Whereabouts),
        caller: &Caller,
        this: &MemberId,
    ) -> Vec<Holding> {
        match whereabouts {
            Whereabouts::Here(here) => {
                let checked = self.check_home_access(daemon, caller, selector, Access::Read);
                match checked.await {
                    Ok(()) => self.held_from_here(&here.id, this),
                    Err(_) => Vec::new(),
                }
            }
            Whereabouts::Elsewhere(elsewhere) => {
                if !self.home_gives_read(daemon, caller, &elsewhere).await {
                    return Vec::new();
                }
                let mut holding = vec![held(&elsewhere.home, HeldCopy::Home)];
                if elsewhere.replica.is_some() {
                    holding.push(held(this, HeldCopy::Replica));
                }
                holding
            }
        }
    }

    async fn home_gives_read(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        elsewhere: &Elsewhere,
    ) -> bool {
        let Ok(home) = joined_machine(daemon, &elsewhere.home).await else {
            return false;
        };
        let given = self.ensure_home_gives(daemon, caller, (elsewhere, &home), Access::Read);
        given.await.is_ok()
    }

    async fn holding_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
        this: &MemberId,
    ) -> Vec<Holding> {
        if let Ok(Some(_)) = self.held_space_id(selector).await {
            if self
                .check_read_here(daemon, caller, selector)
                .await
                .is_err()
            {
                return Vec::new();
            }
            return match self.workspace(selector).await {
                Ok(workspace) => self.held_from_here(&workspace.repository.worktree.id, this),
                Err(_) => Vec::new(),
            };
        }
        let Ok(Some((machine, listed))) = daemon.hub().machine_of(selector).await else {
            return Vec::new();
        };
        let reached = (daemon.hub()).reaches_elsewhere(caller, &listed.space.id, Question::Read);
        match reached.await {
            Ok(true) => vec![held(&machine.id, HeldCopy::Home)],
            _ => Vec::new(),
        }
    }

    /// A worktree whose copy here is a replica has its home elsewhere.
    fn held_from_here(&self, worktree: &WorktreeId, this: &MemberId) -> Vec<Holding> {
        let state = self.store.state();
        if let Some(replica) = replicas::replica(&state, worktree) {
            return vec![
                held(&replica.home, HeldCopy::Home),
                held(this, HeldCopy::Replica),
            ];
        }
        let others = replicas::machines_with(&state, worktree).into_iter();
        let replicas = others.map(|machine| held(&machine, HeldCopy::Replica));
        std::iter::once(held(this, HeldCopy::Home))
            .chain(replicas)
            .collect()
    }
}

#[cfg(test)]
mod tests;

fn held(machine: &MemberId, copy: HeldCopy) -> Holding {
    Holding {
        machine: machine.clone(),
        copy,
    }
}
