use anyhow::{Result, ensure};
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::signals::Wake;
use shoal_daemon_base::workspace_heads::current_head;
use shoal_forge::{
    RepoRequests, items::retarget::RetargetRequests, transport::account::Account, updates::Edited,
};
use shoal_forge_types::{
    PullRequest,
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    updates::{Update, UpdateKind},
};
use shoal_ids::{space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::{
    links::pr::RegistrationKind,
    model::{EventCause, Workspace, WrittenWorktree},
};
use shoal_refs::{BranchName, CommitId};
use shoal_store::{State, Write};
use std::path::Path;

use crate::{
    Links,
    daemon::{BaseMove, Daemon, Records},
    follow_ups::FollowUps,
    wait::changes::{OwnChange, queue_update, record_own_change},
};

impl Links {
    /// A failed merge lookup returns its error as `Ok(Some(_))`: the base's
    /// cleanup waits for the next sweep without reporting a failure.
    pub async fn advance_stack(
        &self,
        daemon: &dyn Daemon,
        base: &Workspace,
        registration: &RegistrationKind,
    ) -> Result<Option<anyhow::Error>> {
        match registration {
            RegistrationKind::Watch { urls, .. } => self.advance(daemon, base, urls).await,
            RegistrationKind::Acknowledgement { .. } => Ok(None),
        }
    }

    /// As [`Self::advance_stack`] for a base the watching space writes without
    /// working there: its other PRs say nothing about that branch.
    pub async fn advance_held_stack(
        &self,
        daemon: &dyn Daemon,
        base: &Workspace,
        registration: &RegistrationKind,
    ) -> Result<Option<anyhow::Error>> {
        let (RegistrationKind::Watch { urls, .. }, Some(branch)) = (registration, base.branch())
        else {
            return Ok(None);
        };
        let urls = match self.pulls_from(base, urls, branch).await {
            Ok(urls) => urls,
            Err(error) => {
                return Ok(Some(
                    error.context(format!("could not check which PRs come from {branch}")),
                ));
            }
        };
        if urls.is_empty() {
            return Ok(None);
        }
        self.advance(daemon, base, &urls).await
    }

    async fn pulls_from(
        &self,
        base: &Workspace,
        urls: &[ItemRef],
        branch: &BranchName,
    ) -> Result<Vec<ItemRef>> {
        let forge = (self.guarded_forge(&base.path, "PR lookup needs an origin remote")).await?;
        let account = self.forges.user_account();
        let mut found = Vec::new();
        for url in urls {
            // The space may watch PRs of other repositories too.
            let Ok(pull) = ItemRef::in_repository(&forge, LinkKind::Pr, &url.clone().into()) else {
                continue;
            };
            if forge.pull_request(&account, &pull).await?.head == *branch {
                found.push(url.clone());
            }
        }
        Ok(found)
    }

    async fn advance(
        &self,
        daemon: &dyn Daemon,
        base: &Workspace,
        urls: &[ItemRef],
    ) -> Result<Option<anyhow::Error>> {
        if base.stacked_worktrees.is_empty() {
            return Ok(None);
        }
        // Its HEAD and remote authorize forge writes for other workspaces.
        self.verify_checked(daemon, base).await?;
        let mut merged = Vec::new();
        for url in urls {
            match self.base_pr_commits(base, url).await {
                Ok(Some(commits)) => merged.extend(commits),
                Ok(None) => return Ok(None),
                Err(error) => {
                    return Ok(Some(
                        error.context(format!("could not check whether {url} merged")),
                    ));
                }
            }
        }
        // The rebase cutoff is HEAD, so commits the merge left out would be
        // dropped from every stacked branch.
        let head = self
            .file_access
            .checked(&self.notifications, &base.path, current_head(base))
            .await?;
        if !merged.contains(&head) {
            return Ok(Some(anyhow::anyhow!(
                "the merged PRs do not contain the base workspace's HEAD"
            )));
        }
        let pulls = self.base_pulls(base, urls).await?;
        let Some(target) = merged_into(&pulls) else {
            return Ok(None);
        };
        let merged_heads: Vec<BranchName> = pulls.into_iter().map(|pull| pull.head).collect();
        // Reload: they may have moved since. The caller holds the item claims of
        // those stacked when it read `base`, so one stacked since waits.
        let stacked = daemon
            .spaces()
            .workspace_in(&base.id, &base.repository.worktree.id)
            .await?
            .repository
            .worktree
            .stacked_worktrees;
        let held = |stacked: &WrittenWorktree| base.stacked_worktrees.contains(stacked);
        if !stacked.iter().all(held) {
            return Ok(Some(anyhow::anyhow!(
                "a workspace was stacked on it during the sweep"
            )));
        }
        let restack = Restack {
            base,
            head: &head,
            merged_heads: &merged_heads,
            target: &target,
            new_base: (base.base_worktree.as_ref())
                .filter(|below| !below.writers.is_empty())
                .map(|below| below.worktree.id.clone()),
            cause: EventCause::Pr,
            account: &self.forges.user_account(),
        };
        for stacked in &stacked {
            self.restack(daemon, stacked, &restack).await?;
        }
        Ok(None)
    }

    async fn base_pr_commits(
        &self,
        base: &Workspace,
        url: &ItemRef,
    ) -> Result<Option<Vec<CommitId>>> {
        let (forge, pull) = self.pr_forge(&base.path, &url.clone().into()).await?;
        forge
            .merged_commits(&self.forges.user_account(), pull.pull()?)
            .await
    }

    async fn base_pulls(&self, base: &Workspace, urls: &[ItemRef]) -> Result<Vec<PullRequest>> {
        let mut pulls = Vec::new();
        for url in urls {
            let (forge, pull) = self.pr_forge(&base.path, &url.clone().into()).await?;
            pulls.push(
                forge
                    .pull_request(&self.forges.user_account(), &pull)
                    .await?,
            );
        }
        Ok(pulls)
    }

    pub async fn restack(
        &self,
        daemon: &dyn Daemon,
        stacked: &WrittenWorktree,
        restack: &Restack<'_>,
    ) -> Result<()> {
        let Restack {
            base,
            head,
            merged_heads,
            target,
            ..
        } = *restack;
        let Some((told, works_there)) = restacker(&self.store.state(), stacked) else {
            return Ok(());
        };
        let worktree = &stacked.worktree.id;
        let workspace = daemon.spaces().workspace_in(&told, worktree).await?;
        self.verify_checked(daemon, &workspace).await?;
        let elsewhere = (!works_there).then_some(&*workspace.path);
        let items = crate::linked::assigned_items(&self.store.state(), &workspace.id, None)?;
        let mut updates = Vec::new();
        let mut retargeted = Vec::new();
        for url in items {
            let outcome = match url.kind().item() {
                Some(ItemKind::Pr) => {
                    let pr = StackedPr {
                        workspace: &workspace,
                        url: &url,
                        merged_heads,
                    };
                    self.retarget_stacked(daemon, pr, restack).await?
                }
                _ => None,
            };
            if let Some(Retarget::Done { from }) = &outcome {
                retargeted.push((url.clone(), Edited::retarget(from, target)));
            }
            // The other items of a space that works elsewhere are not stacked.
            if works_there || outcome.is_some() {
                updates.push(base_merged_update(&url, restack, outcome, elsewhere));
            }
        }
        let target = self.comparison_ref(&workspace, restack).await?;
        self.ensure_base_unchanged(daemon, base, head).await?;
        let message = updates
            .is_empty()
            .then(|| base_merged_message(restack, "", elsewhere));
        let stacked = Stacked {
            id: workspace.id,
            worktree: worktree.clone(),
            base: base.repository.worktree.id.clone(),
            new_base: restack.new_base.clone(),
            target,
            merged_head: head.clone(),
            cause: restack.cause,
        };
        let tell = Tell {
            updates,
            message,
            retargeted,
        };
        let records = self.records.clone();
        let follow_ups = (self.store)
            .write(move |tx| record_restack(&*records, tx, &stacked, tell))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// A remote branch the repository never fetched, such as `origin`'s in a
    /// repository without that remote, leaves the local one to compare with.
    async fn comparison_ref(&self, workspace: &Workspace, restack: &Restack<'_>) -> Result<String> {
        let named = shoal_git::remote_ref(REMOTE, restack.target.as_str());
        let fetched = shoal_git::ref_exists(&workspace.path, &named);
        let fetched = (self.file_access)
            .checked(&self.notifications, &workspace.path, fetched)
            .await?;
        Ok(match fetched {
            true => named,
            false => shoal_git::local_ref(restack.target),
        })
    }

    async fn retarget_stacked(
        &self,
        daemon: &dyn Daemon,
        pr: StackedPr<'_>,
        restack: &Restack<'_>,
    ) -> Result<Option<Retarget>> {
        let Restack {
            base,
            head,
            target,
            account,
            ..
        } = *restack;
        let StackedPr {
            workspace,
            url,
            merged_heads,
        } = pr;
        let lookup = async {
            let (forge, pull) = self.pr_forge(&workspace.path, &url.clone().into()).await?;
            let number = pull.pull()?;
            let current = forge.pull_request(account, &pull).await?.base;
            Ok::<_, anyhow::Error>(
                merged_heads
                    .contains(&current)
                    .then_some((forge, number, current)),
            )
        }
        .await;
        let (forge, number, from) = match lookup {
            Ok(Some(pr)) => pr,
            Ok(None) => return Ok(None),
            Err(error) => return Ok(Some(Retarget::Failed(error))),
        };
        // Lookups take time; recheck what authorizes the write right before it.
        self.verify_checked(daemon, workspace).await?;
        self.ensure_base_unchanged(daemon, base, head).await?;
        Ok(Some(match forge.retarget(account, number, target).await {
            Ok(()) => Retarget::Done { from },
            Err(error) => Retarget::Failed(error),
        }))
    }

    /// Under `FileAccess::checked`, since the worktree may be in another
    /// directory than the workspace the sweep is handling.
    async fn verify_checked(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        self.file_access
            .checked(
                &self.notifications,
                &workspace.path,
                daemon.spaces().verify_worktree(workspace),
            )
            .await
    }

    async fn ensure_base_unchanged(
        &self,
        daemon: &dyn Daemon,
        base: &Workspace,
        head: &CommitId,
    ) -> Result<()> {
        let current = async {
            daemon.spaces().verify_worktree(base).await?;
            current_head(base).await
        };
        anyhow::ensure!(
            self.file_access
                .checked(&self.notifications, &base.path, current)
                .await?
                == *head,
            "the base workspace's HEAD changed while restacking; retrying next sweep"
        );
        Ok(())
    }
}

/// The space a restack of the worktree acts through and tells, and whether it
/// works there: the one that does, or else the first that writes it.
fn restacker(state: &State, stacked: &WrittenWorktree) -> Option<(SpaceId, bool)> {
    let worker = shoal_store::spaces::working_in(state, &stacked.worktree.id).next();
    worker
        .map(|worker| (worker.id.clone(), true))
        .or_else(|| Some((stacked.writer()?.id.clone(), false)))
}

fn merged_into(pulls: &[PullRequest]) -> Option<BranchName> {
    let outside = |pull: &&PullRequest| !pulls.iter().any(|other| other.head == pull.base);
    let last = pulls.iter().rev().find(outside).or(pulls.last());
    last.map(|pull| pull.base.clone())
}

pub struct Restack<'a> {
    pub base: &'a Workspace,
    pub head: &'a CommitId,
    pub merged_heads: &'a [BranchName],
    pub target: &'a BranchName,
    pub new_base: Option<WorktreeId>,
    pub cause: EventCause,
    pub account: &'a Account,
}

/// The remote whose branch a stacked workspace rebases onto after its base's
/// PR merged.
const REMOTE: &str = "origin";

struct Tell {
    updates: Vec<Update>,
    message: Option<String>,
    retargeted: Vec<(ItemRef, Edited)>,
}

struct Stacked {
    /// The space told of the move.
    id: SpaceId,
    worktree: WorktreeId,
    base: WorktreeId,
    new_base: Option<WorktreeId>,
    target: String,
    merged_head: CommitId,
    cause: EventCause,
}

struct StackedPr<'a> {
    workspace: &'a Workspace,
    url: &'a ItemRef,
    merged_heads: &'a [BranchName],
}

enum Retarget {
    Done { from: BranchName },
    Failed(anyhow::Error),
}

fn base_merged_update(
    url: &ItemRef,
    restack: &Restack<'_>,
    retargeted: Option<Retarget>,
    elsewhere: Option<&Path>,
) -> Update {
    let target = restack.target;
    let retargeted = match retargeted {
        None => String::new(),
        Some(Retarget::Done { .. }) => format!("; Shoal retargeted this PR to {target}"),
        Some(Retarget::Failed(error)) => {
            format!("; retargeting this PR to {target} failed: {error:#}")
        }
    };
    Update {
        url: url.to_string(),
        kind: UpdateKind::BaseMerged,
        message: base_merged_message(restack, &retargeted, elsewhere),
        delivery: uuid::Uuid::new_v4().to_string(),
        check: None,
        workspace: None,
    }
}

/// `elsewhere` is the stacked worktree's path, for a space that works in
/// another.
fn base_merged_message(
    restack: &Restack<'_>,
    retargeted: &str,
    elsewhere: Option<&Path>,
) -> String {
    let (target, head) = (restack.target, restack.head);
    let base = restack.base;
    let base = match base.branch() {
        Some(branch) if branch.as_str() != base.name.as_str() => {
            format!("{} ({branch})", base.name)
        }
        _ => base.name.to_string(),
    };
    let place = elsewhere.map_or_else(String::new, |path| format!(" in {}", path.display()));
    let rebase = format!("git fetch {REMOTE} && git rebase --onto {REMOTE}/{target} {head}");
    format!(
        "Base workspace {base} merged into {target}{retargeted}. Rebase onto it{place}: {rebase}"
    )
}

/// Does nothing once the workspace no longer builds on its old base: another
/// sweep or a manual change already moved it.
fn record_restack(
    records: &dyn Records,
    tx: &Write<'_>,
    stacked: &Stacked,
    tell: Tell,
) -> Result<FollowUps> {
    let Tell {
        updates,
        message,
        retargeted,
    } = tell;
    let id = &stacked.id;
    if let Some(new_base) = &stacked.new_base {
        ensure!(
            !shoal_store::spaces::worktree_builds_on(&tx.state(), new_base, &stacked.worktree),
            "the workspace's new base builds on it; stacking it there would make a cycle"
        );
    }
    let moved = BaseMove {
        from: &stacked.base,
        new_base: stacked.new_base.as_ref(),
        target: &stacked.target,
        merged_head: &stacked.merged_head,
        cause: stacked.cause,
    };
    if !records.bases().change_base(tx, &stacked.worktree, &moved)? {
        return Ok(FollowUps::default());
    }
    let mut follow_ups = FollowUps::default();
    for update in updates {
        follow_ups = follow_ups.and(queue_update(tx, id, update)?);
    }
    if let Some(message) = message {
        let alert = NewAlert::shoal(AlertKind::BaseChanged, About::default(), message);
        records.alerts().queue_alert_in(tx, id, &alert)?;
        follow_ups = follow_ups.and(FollowUps::wake(Wake::Messages));
    }
    for (url, edited) in retargeted {
        let change = OwnChange {
            url: url.url(),
            authored: Vec::new(),
            state: None,
            edited,
        };
        record_own_change(tx, id, change)?;
    }
    Ok(follow_ups)
}

#[cfg(test)]
mod tests;
