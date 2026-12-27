//! A launch that names no branch, and no issue in a mode that opens a worktree
//! at its start, begins without one. Its agent adds the worktree once it knows
//! the work, from the base the launch names.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_protocol::launches::{ItemChoice, Launch};

use super::{
    shape::Shape,
    space::{Placed, PlacedWorktree, Placement},
};
use crate::{
    config::modes::{self, BuildOutputs, ModeName, ModeWorktree},
    forge::items::reference::ItemInput,
    model::{Repository, Workspace},
    scope::Caller,
    start_plan::{Creation, Planned},
    starts::StartIssue,
    workspace::outputs,
};
use shoal_core::launches;

pub mod check;

pub(super) struct Settled {
    pub repo: Option<Repository>,
    pub creation: Option<Creation>,
    pub issue: Option<StartIssue>,
}

pub(super) enum Settling {
    New(Box<Settled>),
    Existing(Box<Workspace>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Start,
    Check,
}

impl Reading {
    pub fn fetches(self) -> bool {
        self == Self::Start
    }

    fn picks(self) -> bool {
        self == Self::Check
    }
}

impl Spaces {
    pub(super) async fn place_space(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        caller: &Caller,
    ) -> Result<Placed> {
        let settled = match self
            .settle_home(daemon, launch, shape, Reading::Start, caller)
            .await?
        {
            Settling::New(settled) => *settled,
            Settling::Existing(workspace) => {
                let worker = super::workspace::on_branch(launch, &workspace);
                return Ok(Placed::Worker(Box::new(worker)));
            }
        };
        let Settled {
            repo,
            creation,
            issue,
        } = settled;
        let worktree = match creation {
            Some(creation) if !creation.unsettled() => {
                Planned::Opens(PlacedWorktree::Opening(Box::new(creation.opening()?)))
            }
            Some(creation) => {
                launches::ensure_begins_as_chat(launch)?;
                let base = (repo.as_ref()).zip(creation.base.as_deref());
                let base = match base {
                    Some((repo, base)) => {
                        let awaited = !launch.blockers.is_empty();
                        Some(self.start_base(repo, base, awaited).await?)
                    }
                    None => None,
                };
                Planned::Left { base }
            }
            None => match &launch.write {
                Some(worktree) => Planned::Opens(PlacedWorktree::Existing(worktree.clone())),
                None => Planned::NONE,
            },
        };
        let outputs = match (&repo, worktree.opened()) {
            (Some(repo), Some(_)) => (outputs::of_mode(daemon, &repo.id, &shape.mode)).await?,
            _ => BuildOutputs::Seeded,
        };
        Ok(Placed::New(Box::new(Placement {
            repository: repo.map(|repo| repo.id),
            worktree,
            outputs,
            issue,
        })))
    }

    pub(super) async fn settle_home(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<Settling> {
        if shape.worktree && !shape.branch {
            return self
                .settle_at_commit(daemon, launch, shape, reading, caller)
                .await;
        }
        if launch.write.is_some() {
            let (repo, issue) = self
                .settle_checkout(daemon, launch, shape, reading, caller)
                .await?;
            return Ok(Settling::New(Box::new(Settled {
                repo: Some(repo),
                creation: None,
                issue,
            })));
        }
        if shape.worktree {
            let settling = self.settle_workspace(daemon, launch, reading, caller);
            return match settling.await? {
                Settling::New(settled) => {
                    let settled = self.leave_to_agent(daemon, *settled, &shape.mode);
                    Ok(Settling::New(Box::new(settled.await?)))
                }
                existing @ Settling::Existing(_) => Ok(existing),
            };
        }
        launches::ensure_begins_as_chat(launch)?;
        if !shape.repository {
            launches::ensure_no_repository(launch, &shape.mode)?;
            return Ok(Settling::New(Box::new(Settled {
                repo: None,
                creation: None,
                issue: None,
            })));
        }
        let (repo, issue) = self
            .settle_checkout(daemon, launch, shape, reading, caller)
            .await?;
        Ok(Settling::New(Box::new(Settled {
            repo: Some(repo),
            creation: None,
            issue,
        })))
    }

    /// A mode whose agent adds its worktree itself leaves it what the start
    /// does not already decide. The start still opens one whose base space has
    /// no branch yet, since preparations wait for that branch.
    async fn leave_to_agent(
        &self,
        daemon: &dyn Daemon,
        settled: Settled,
        mode: &ModeName,
    ) -> Result<Settled> {
        let Settled {
            repo: Some(repo),
            creation: Some(creation),
            issue,
        } = settled
        else {
            return Ok(settled);
        };
        let left = creation.agent_can_open()
            && !self.awaits_base(&repo, creation.base.as_deref()).await?
            && {
                let settings = daemon
                    .settings()
                    .repository_settings_with_templates(&repo.id)
                    .await?;
                modes::get(&settings.modes, mode)?.worktree == ModeWorktree::ByAgent
            };
        Ok(Settled {
            repo: Some(repo),
            creation: Some(match left {
                true => creation.left_to_agent(),
                false => creation,
            }),
            issue,
        })
    }

    async fn settle_at_commit(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<Settling> {
        let (repo, issue) = self
            .settle_checkout(daemon, launch, shape, reading, caller)
            .await?;
        let creation = Creation {
            base: launch.base.clone(),
            at_commit: true,
            options: super::workspace::creation_options(launch),
            ..Creation::default()
        };
        Ok(Settling::New(Box::new(Settled {
            repo: Some(repo),
            creation: Some(creation),
            issue,
        })))
    }

    async fn settle_checkout(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        reading: Reading,
        caller: &Caller,
    ) -> Result<(Repository, Option<StartIssue>)> {
        let (named, issue) = launches::chat_target(launch)?;
        let issue = named_issue(issue, reading.picks())?;
        let state = self.launch_state(daemon, launch, caller).await?;
        let target = self.target(daemon, launch, named, issue, &state).await?;
        let issue = match &target.issue {
            Some(issue) => {
                let by_url = shape.takes_unread_issue(launch);
                let read = self.launch_issue(daemon, issue, (&target.repo.id, by_url), caller);
                Some(read.await?)
            }
            None => None,
        };
        Ok((target.repo, issue))
    }
}

/// Only one the launch names, since a pick needs a terminal.
fn named_issue(issue: Option<ItemChoice>, picks: bool) -> Result<Option<ItemInput>> {
    match issue {
        Some(ItemChoice::Pick) => {
            ensure!(
                picks,
                "missing issue; pass --issue <number or URL> in non-interactive mode"
            );
            Ok(None)
        }
        Some(ItemChoice::Named(issue)) => Ok(Some(issue)),
        None => Ok(None),
    }
}
