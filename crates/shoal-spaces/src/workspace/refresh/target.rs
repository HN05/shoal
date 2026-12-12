//! What a workspace was made from, and the commit that has now.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, bail};
use shoal_daemon_base::callers::reach::Question;
use shoal_refs::CommitId;

use crate::workspace::copies::Source;
use crate::{
    forge::{PullRequest, items::reference::ItemInput, numbers::PullNumber},
    git::{self, default_branch::DefaultBranchLookup},
    model::{CopiedFrom, Head, MadeFor, Repository, Workspace},
    protocol::{ItemContext, PullHead},
    scope::Caller,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

pub(super) enum Target {
    /// The branch `reference` on `remote`.
    Upstream { remote: String, reference: String },
    /// The revision the branch builds on, resolved as `--base` resolves it:
    /// its base workspace's branch, or the branch its recorded base names.
    Base(String),
    /// Synced first.
    DefaultBranch,
    /// The branch a workspace at a commit was made for, by the name given.
    BranchTip(String),
    /// As the forge reported it.
    PrHead(PullHead),
    /// The head of the fork's PR that the workspace's branch pushes to, as
    /// the forge reported it, fetched through `origin`'s ref for it, which
    /// needs no login for the fork. The workspace is read again under the
    /// Git gate, since its branch may be renamed meanwhile.
    ForkHead { head: PullHead, workspace: SpaceId },
    /// The live workspace a copy copied, whose files it takes again.
    Copy(SpaceId),
    /// Something that never moves, such as a tag, by how a reader knows it.
    Fixed(String),
}

pub(super) enum Found {
    Fixed(String),
    Moving(Move),
    /// The live workspace as a copy starts from it, and the command that
    /// makes a fresh copy of it.
    Copy {
        source: Box<Source>,
        fresh: String,
    },
}

/// The commit, how Git or Shoal names what holds it, and how the workspace
/// gets there.
pub(super) struct Move {
    pub(super) commit: CommitId,
    pub(super) label: String,
    pub(super) how: How,
}

pub(super) enum How {
    FastForward,
    /// Check out the commit, without a branch, as where it starts.
    Restart,
}

impl Spaces {
    /// Reads a PR's head from the forge as `caller`.
    pub(super) async fn refresh_target(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<Target> {
        if let Some(copied) = &workspace.copied_from {
            return self.copy_target(daemon, workspace, copied, caller).await;
        }
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        match &workspace.head {
            Head::Branch(branch) => match git::fork_head::pull_pushed_to(workspace).await? {
                Some(number) => Ok(Target::ForkHead {
                    head: self
                        .read_pull_head(daemon, workspace, number, caller)
                        .await?,
                    workspace: workspace.id.clone(),
                }),
                None => branch_target(&repo, workspace, branch).await,
            },
            Head::Commit(at) => match &at.made_for {
                Some(MadeFor::Pr(number)) => self.pr_head(daemon, workspace, *number, caller).await,
                Some(MadeFor::Ref(name)) => made_for_ref(&repo, name).await,
                None => Ok(Target::Fixed(format!(
                    "commit {}",
                    at.commit.abbreviated(7)
                ))),
            },
        }
    }

    /// The live workspace it copied, which `caller`'s scope must reach as it
    /// must to copy it. A copy of a checkpoint never moves.
    async fn copy_target(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        copied: &CopiedFrom,
        caller: &Caller,
    ) -> Result<Target> {
        match (copied.checkpoint, &copied.workspace) {
            (Some(number), Some(source)) => Ok(Target::Fixed(format!(
                "checkpoint {number} of {}",
                source.name
            ))),
            (Some(number), None) => Ok(Target::Fixed(format!("checkpoint {number}"))),
            (None, Some(source)) => {
                let message = format!(
                    "workspace processes copy only their own workspace and those below it, and {} is outside this one's scope; ask the user to refresh {}",
                    source.name, workspace.name
                );
                let coordination = daemon.coordination();
                let at = daemon.coordination_daemon();
                (coordination.ensure_reaches_named(
                    at,
                    caller,
                    &source.id,
                    message,
                    Question::Control,
                ))
                .await?;
                Ok(Target::Copy(source.id.clone()))
            }
            (None, None) => match self.removed_source_name(&workspace.id) {
                Some(name) => bail!("source {name} was removed; nothing to refresh from"),
                None => bail!(
                    "the source of {} was removed; nothing to refresh from",
                    workspace.name
                ),
            },
        }
    }

    /// Read as `caller`.
    async fn pr_head(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        number: PullNumber,
        caller: &Caller,
    ) -> Result<Target> {
        let head = self.read_pull_head(daemon, workspace, number, caller);
        Ok(Target::PrHead(head.await?))
    }

    /// PR `number`'s head as the forge reports it to `caller`.
    async fn read_pull_head(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        number: PullNumber,
        caller: &Caller,
    ) -> Result<PullHead> {
        let context = ItemContext::space(SpaceSelector::id(&workspace.id));
        let pull = ItemInput::Number(number.get());
        let pull = daemon.items().pull_request(&context, &pull, caller).await?;
        pull_head(pull)
    }

    /// Fetches what it names on a remote. The caller holds the repository's
    /// Git gate.
    pub(super) async fn find_target(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        target: Target,
    ) -> Result<Found> {
        let (commit, label, how) = match target {
            Target::Fixed(what) => return Ok(Found::Fixed(what)),
            Target::Copy(id) => {
                let fresh = format!(
                    "shoal start --copy {}",
                    shoal_selectors::Selector::from(self.workspace_by_id(&id).await?.number)
                );
                let source = Box::new(self.live_copy_source(daemon, &id).await?);
                return Ok(Found::Copy { source, fresh });
            }
            Target::Upstream { remote, reference } => {
                let commit = git::fetch::reference(&repo.path, &remote, &reference).await?;
                let branch = git::strip_local(&reference).unwrap_or(&reference);
                (commit, format!("{remote}/{branch}"), How::FastForward)
            }
            Target::Base(base) => {
                let revision = self.new_branch_base(repo, Some(&base)).await?;
                let commit = resolve(repo, &revision, short_ref(&base)).await?;
                (commit, short_ref(&base).to_owned(), How::FastForward)
            }
            Target::DefaultBranch => {
                let default =
                    git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await?;
                let commit = resolve(repo, &git::local_ref(&default), default.as_str()).await?;
                (commit, default.to_string(), How::FastForward)
            }
            Target::BranchTip(name) => {
                let start = self.resolve_revision(repo, Some(&name)).await?;
                (start.at.commit, name, How::Restart)
            }
            Target::PrHead(head) => {
                let start = super::super::commits::pull_head(repo, &head).await?;
                let label = format!("{}'s head", head.number.selector());
                (start.at.commit, label, How::Restart)
            }
            Target::ForkHead { head, workspace } => {
                let start = super::super::commits::pull_head(repo, &head).await?;
                let workspace = self.workspace_by_id(&workspace).await?;
                let branch = workspace.require_branch("refreshing a fork PR's branch")?;
                let commit = &start.at.commit;
                git::fork_head::record_head(&workspace.path, branch, head.number, commit).await?;
                let label = format!("{}'s head", head.number.selector());
                (start.at.commit, label, How::FastForward)
            }
        };
        Ok(Found::Moving(Move { commit, label, how }))
    }
}

/// Its upstream, else its base workspace's branch or the branch its
/// recorded base names, else the default branch.
async fn branch_target(
    repo: &Repository,
    workspace: &Workspace,
    branch: &shoal_refs::BranchName,
) -> Result<Target> {
    if let Some((remote, reference)) = git::upstream::branch(repo, &git::local_ref(branch)).await? {
        return Ok(Target::Upstream { remote, reference });
    }
    if let Some(base) =
        (workspace.base_worktree.as_ref()).and_then(|base| base.worktree.branch.clone())
    {
        return Ok(Target::Base(base.into()));
    }
    let default = git::default_branch::resolve(&repo.path, DefaultBranchLookup::Cached).await;
    Ok(match (workspace.checkout.base_ref(), default) {
        (Some(base), Ok(default)) if base != git::local_ref(&default) => {
            Target::Base(base.to_owned())
        }
        _ => Target::DefaultBranch,
    })
}

/// A branch's tip. A tag never moves.
async fn made_for_ref(repo: &Repository, name: &str) -> Result<Target> {
    // A branch only a remote has, never fetched, resolves to nothing here.
    let reference = git::symbolic_revision(&repo.path, name, git::run_isolated).await;
    Ok(match reference {
        Ok(reference) if reference.starts_with("refs/tags/") => {
            Target::Fixed(format!("tag {name}"))
        }
        _ => Target::BranchTip(name.to_owned()),
    })
}

/// The ref its forge serves it under, else its branch here, at the commit
/// the forge reported.
fn pull_head(pull: PullRequest) -> Result<PullHead> {
    let reference = match pull.head_ref {
        Some(reference) => reference,
        None if !pull.fork => git::local_ref(&pull.head),
        None => bail!(
            "{} comes from a fork, and its forge serves no ref for a fork's head",
            pull.number.selector()
        ),
    };
    let commit = (pull.head_commit)
        .with_context(|| format!("{} reports no head commit", pull.number.selector()))?;
    Ok(PullHead {
        number: pull.number,
        reference,
        commit,
        base: None,
    })
}

async fn resolve(repo: &Repository, revision: &str, label: &str) -> Result<CommitId> {
    git::resolve_commit(&repo.path, revision, git::run_isolated)
        .await
        .with_context(|| format!("{label} is not a commit here"))
}

fn short_ref(reference: &str) -> &str {
    git::strip_local(reference)
        .or_else(|| git::strip_remote(reference))
        .unwrap_or(reference)
}
