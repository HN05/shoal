use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::workspace_heads::current_head;
use shoal_forge::transport::account::Account;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

use super::{code::Folded, parties::Parties};
use crate::daemon::{Onto, Restack};
use crate::{
    git::default_branch::{self, DefaultBranchLookup},
    model::{EventCause, Space, SpaceRef, Workspace},
    scope::Caller,
};
use shoal_daemon_base::{callers::Requester, claims::Claim};

impl Spaces {
    /// One child that cannot move stops the absorb before the removal, which
    /// would take it.
    pub(super) async fn lift_children(
        &self,
        daemon: &dyn Daemon,
        parties: &Parties,
        folded: &Folded,
        caller: &Caller,
    ) -> Result<Vec<SpaceRef>> {
        let account = self.forges.account(caller.actor());
        let _claim = self.claim_stack_items(parties).await?;
        let children = self.children(&parties.target.id).await?;
        let stack = self.absorbed_stack(daemon, parties, folded).await?;
        let restack =
            |id: &SpaceId| (stack.as_ref()).map(|(base, ways)| ways.of(id).restack(base, &account));
        for child in &children {
            (self.move_up_one_level(daemon, &child.id, restack(&child.id).as_ref()))
                .await
                .with_context(|| {
                    format!(
                        "{} could not move up, so the absorbed space stays",
                        child.name
                    )
                })?;
        }
        let stacked = stack.iter().flat_map(|(base, _)| base.stacked_writers());
        for other in stacked.filter(|stacked| !children.iter().any(|child| child.id == stacked.id))
        {
            if let Some(restack) = restack(&other.id) {
                daemon.pull_requests().restack(&other.id, &restack).await?;
            }
        }
        Ok(children)
    }

    async fn claim_stack_items(&self, parties: &Parties) -> Result<Claim> {
        let ids = self.stack_claim_ids(parties).await?;
        let claim = self.claims.space_items(&ids).await?;
        let now = self.stack_claim_ids(parties).await?;
        ensure!(
            now.iter().all(|id| ids.contains(id)),
            "a workspace came to build on {} meanwhile; absorb it again",
            parties.target.name
        );
        Ok(claim)
    }

    async fn stack_claim_ids(&self, parties: &Parties) -> Result<Vec<SpaceId>> {
        let (target, into) = (&parties.target.id, &parties.into.id);
        let mut ids = vec![target.clone(), into.clone()];
        ids.extend(
            self.children(target)
                .await?
                .into_iter()
                .map(|child| child.id),
        );
        if parties.target.worktree().is_some() {
            let base = self.workspace_by_id(target).await?;
            ids.extend(base.stacked_writers().map(|stacked| stacked.id.clone()));
        }
        Ok(ids)
    }

    async fn absorbed_stack(
        &self,
        daemon: &dyn Daemon,
        parties: &Parties,
        folded: &Folded,
    ) -> Result<Option<(Workspace, Ways)>> {
        let Some(target) = parties.target.to_workspace() else {
            return Ok(None);
        };
        let base = self.workspace_by_id(&target.id).await?;
        if base.stacked_worktrees.is_empty() {
            return Ok(None);
        }
        let head = current_head(&base).await?;
        if let Some(source) = &folded.source {
            ensure!(
                head == *source,
                "{} moved after its branch merged; absorb it again",
                base.name
            );
        }
        let merged = (folded.merge.as_ref()).map(|merge| RestackParts {
            head: head.clone(),
            merged_heads: base.branch().cloned().into_iter().collect(),
            target: merge.into.clone(),
            onto: Onto::Local,
            new_base: Some(parties.into.id.clone()),
        });
        let aside = self.restack_aside(daemon, &base, head).await?;
        let ways = Ways {
            merged,
            held: RestackParts {
                onto: Onto::Held,
                ..aside.clone()
            },
            aside,
            under_taker: self.taker_and_bases(&parties.into).await?,
        };
        Ok(Some((base, ways)))
    }

    async fn restack_aside(
        &self,
        daemon: &dyn Daemon,
        base: &Workspace,
        head: CommitId,
    ) -> Result<RestackParts> {
        let merged_heads = base.branch().cloned().into_iter().collect();
        let own_base = (base.base_worktree.as_ref())
            .and_then(|own| Some((own.writer()?.id.clone(), own.worktree.branch.clone()?)));
        Ok(match own_base {
            Some((id, branch)) => RestackParts {
                head,
                merged_heads,
                target: branch,
                onto: Onto::Local,
                new_base: Some(id),
            },
            None => {
                let repo = daemon
                    .repositories()
                    .repository(crate::repository::Selector::from(base.repository_id()))
                    .await?;
                let default = default_branch::resolve(&repo.path, DefaultBranchLookup::Cached);
                RestackParts {
                    head,
                    merged_heads,
                    target: default.await?,
                    onto: Onto::Remote,
                    new_base: None,
                }
            }
        })
    }

    /// Nearest first.
    async fn taker_and_bases(&self, space: &Space) -> Result<Vec<SpaceId>> {
        let mut bases = vec![space.id.clone()];
        let mut next = space
            .to_workspace()
            .and_then(|workspace| Some(workspace.base_writer()?.id.clone()));
        while let Some(base) = next.filter(|base| !bases.contains(base)) {
            next = match self
                .find_space(&base)
                .await?
                .and_then(|space| space.into_workspace().ok())
            {
                Some(workspace) => workspace.base_writer().map(|writer| writer.id.clone()),
                None => None,
            };
            bases.push(base);
        }
        Ok(bases)
    }
}

struct Ways {
    merged: Option<RestackParts>,
    aside: RestackParts,
    /// For the workspace that took the work and those its branch builds on:
    /// that branch holds the work, so neither it nor one below it drops the
    /// work by a rebase.
    held: RestackParts,
    /// The workspace that merged the work and those its branch builds on, which
    /// cannot build on that branch in turn.
    under_taker: Vec<SpaceId>,
}

impl Ways {
    fn of(&self, id: &SpaceId) -> &RestackParts {
        match &self.merged {
            Some(_) if self.under_taker.contains(id) => &self.held,
            Some(merged) => merged,
            None => &self.aside,
        }
    }
}

#[derive(Clone)]
struct RestackParts {
    head: CommitId,
    merged_heads: Vec<BranchName>,
    target: BranchName,
    onto: Onto,
    new_base: Option<SpaceId>,
}

impl RestackParts {
    fn restack<'a>(&'a self, base: &'a Workspace, account: &'a Account) -> Restack<'a> {
        Restack {
            base,
            head: &self.head,
            merged_heads: &self.merged_heads,
            target: &self.target,
            onto: self.onto,
            new_base: self.new_base.clone(),
            cause: EventCause::Absorbed,
            account,
        }
    }
}
