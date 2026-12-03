//! The candidates for a target: Shoal's records from this machine's daemon,
//! and the current repository's branches, each lookup under a short limit.
use std::{collections::HashMap, ffi::OsStr, future::Future, path::Path, time::Duration};

use anyhow::{Context as _, Result};
use clap_complete::engine::CompletionCandidate;

use super::{decorate::Target, typed::Typed};
use crate::paths::PathsExt;
use crate::{
    cli::ui,
    client::connection::CommandPaths,
    client::leases,
    model::{Space, Workspace},
    paths::Paths,
    scoping::Scoping,
    workspace_context::{ScopeOrder, WorkspaceContext},
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::model::Offer;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

impl Typed {
    pub(super) fn complete(&self, target: Target, current: &OsStr) -> Vec<CompletionCandidate> {
        let Some(current) = current.to_str() else {
            return vec![];
        };
        let target = match target {
            Target::RemovedSpaces => self.restore.target(),
            target => target,
        };
        if matches!(target, Target::Commands) {
            return self
                .command_names()
                .into_iter()
                .filter(|name| name.starts_with(current))
                .map(CompletionCandidate::new)
                .collect();
        }
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return vec![];
        };
        let values = runtime.block_on(live(self.candidates(target, current)));
        let Ok(mut values) = values else {
            return vec![];
        };
        let workspaces = matches!(
            target,
            Target::Workspaces | Target::Spaces | Target::ResumeSpaces | Target::RemovedSpaces
        );
        values.retain(|value| {
            value.get_value().to_str().is_some_and(|s| {
                s.starts_with(current)
                    && !s.chars().any(char::is_control)
                    && !(workspaces && s != current && self.named.iter().any(|name| name == s))
            })
        });
        values.sort_by(|a, b| a.get_value().cmp(b.get_value()));
        values.dedup_by(|a, b| a.get_value() == b.get_value());
        values
    }

    async fn candidates(&self, target: Target, current: &str) -> Result<Vec<CompletionCandidate>> {
        if matches!(target, Target::Refs | Target::Branches) {
            let directory = self.directory.as_deref().context("no current directory")?;
            return branch_candidates(directory, target).await;
        }
        let paths = CommandPaths::from(Paths::of_command(&self.env, self.state.clone())?);
        if matches!(target, Target::Repositories) {
            return Ok(repository_candidates(
                &crate::client::repositories::list(&paths).await?,
                current,
            ));
        }
        if matches!(target, Target::ApprovalRequests) {
            let requests = crate::client::approvals::list(&paths, None).await?;
            return Ok(requests
                .iter()
                .filter(|r| r.status == shoal_protocol::approvals::DecisionStatus::Pending)
                .map(|r| {
                    CompletionCandidate::new(r.number.to_string())
                        .help(Some(crate::cli::commands::approval_summary(r).into()))
                })
                .collect());
        }
        if matches!(target, Target::Threads) {
            let open = shoal_protocol::threads::ThreadState::Open;
            let threads = crate::client::threads::list(&paths, None, open)
                .await?
                .threads;
            return Ok(threads
                .iter()
                .map(|thread| {
                    CompletionCandidate::new(thread.number.to_string())
                        .help(Some(crate::cli::commands::thread_summary(thread).into()))
                })
                .collect());
        }
        let workspaces = crate::client::spaces::list(&paths).await?.into_workspaces();
        if matches!(target, Target::Workspaces | Target::Spaces) {
            let offers = self.offers(&paths).await;
            let mut candidates: Vec<_> = (workspaces.iter())
                .filter_map(|w| {
                    let candidate = space_candidate(w.number, &w.name);
                    offered(candidate, w.name.to_string(), offers.get(&w.id))
                })
                .collect();
            if target == Target::Spaces {
                candidates.extend(chat_candidates(&paths, &offers).await?);
            }
            return Ok(candidates);
        }
        if matches!(target, Target::ResumeSpaces) {
            let summaries = ui::saved_summaries(&paths).await;
            let mut candidates: Vec<_> = workspaces
                .into_iter()
                .map(|w| {
                    let status = ui::saved_status(summaries.get(&w.id))
                        .map_or_else(|| ui::NOTHING_TO_RESUME.into(), |(text, _)| text);
                    let help = format!("{}: {status}", w.name);
                    space_candidate(w.number, &w.name).help(Some(help.into()))
                })
                .collect();
            candidates.extend(stopped_chat_candidates(
                crate::client::spaces::list(&paths).await?.into_chats(),
            ));
            return Ok(candidates);
        }
        if matches!(target, Target::RemovedSpaces) {
            let removed = crate::client::removal::removed(&paths).await?;
            return Ok((removed.into_iter())
                .map(|space| {
                    let help = format!("{} (removed)", space.name);
                    CompletionCandidate::new(space.space_id.to_string()).help(Some(help.into()))
                })
                .collect());
        }
        let workspace = self
            .workspace(&workspaces)
            .context("no current workspace")?
            .id
            .clone();
        let mut names = vec![];
        match target {
            Target::Pools | Target::Members | Target::ResourceNames => {
                let overview = leases::resources(SpaceSelector::id(&workspace))
                    .send(&paths)
                    .await?;
                match target {
                    Target::Pools => names.extend(overview.pools.into_iter().map(|p| p.name)),
                    Target::Members => names.extend(
                        overview
                            .pools
                            .into_iter()
                            .filter(|p| Some(&p.name) == self.pool.as_ref())
                            .flat_map(|p| p.resources.into_iter().map(|r| r.name)),
                    ),
                    _ => names.extend(
                        overview
                            .leases
                            .into_iter()
                            .filter(|l| Some(&l.pool) == self.pool.as_ref())
                            .map(|l| l.name),
                    ),
                }
            }
            Target::Ports | Target::ReservedPorts => {
                if matches!(target, Target::Ports) {
                    let catalog = leases::port_catalog(SpaceSelector::id(&workspace))
                        .send(&paths)
                        .await?;
                    names.extend(catalog.configured.into_keys());
                }
                let overview = leases::ports(SpaceSelector::id(&workspace))
                    .send(&paths)
                    .await?;
                names.extend(overview.reserved.into_iter().map(|p| p.name));
            }
            Target::SimNames => {
                let simulators =
                    leases::simulator_devices(&paths, Some(SpaceSelector::id(&workspace))).await?;
                names.extend(simulators.into_iter().filter_map(|s| s.lease_name));
            }
            Target::Commands
            | Target::Repositories
            | Target::Refs
            | Target::Branches
            | Target::Workspaces
            | Target::Spaces
            | Target::ResumeSpaces
            | Target::RemovedSpaces
            | Target::ApprovalRequests
            | Target::Threads => unreachable!(),
        }
        Ok(names.into_iter().map(CompletionCandidate::new).collect())
    }

    /// The daemon's verdicts on this machine's spaces for the typed command's
    /// request. None, which offers every space, without a request or while the
    /// daemon cannot say.
    async fn offers(&self, paths: &CommandPaths) -> HashMap<SpaceId, Offer> {
        let Some(acting) = &self.acting else {
            return HashMap::new();
        };
        let judged = crate::client::spaces::judged_here(paths, acting.operation()).await;
        let judged = judged.unwrap_or_default().into_iter();
        judged.map(|judged| (judged.space, judged.offer)).collect()
    }

    /// The explicitly typed workspace, else the one containing the current
    /// directory, else the scoped execution's own workspace.
    fn workspace<'a>(&self, workspaces: &'a [Workspace]) -> Option<&'a Workspace> {
        WorkspaceContext::from_directory(workspaces, self.directory.as_deref()).resolve(
            self.workspace.as_ref(),
            Scoping::of_workspace(&self.env),
            ScopeOrder::AfterDirectory,
        )
    }
}

pub(super) async fn live<T>(lookup: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(Duration::from_millis(500), lookup)
        .await
        .context("live completion lookup timed out")?
}

/// A space as completion offers it: its number, which selects it, with
/// its name, which does not, as its description.
fn space_candidate(number: SpaceNumber, name: &SpaceName) -> CompletionCandidate {
    CompletionCandidate::new(number.to_string()).help(Some(name.to_string().into()))
}

fn chat_candidate(chat: &Space, kind: &str) -> CompletionCandidate {
    let help = format!("{} ({kind})", chat.name);
    CompletionCandidate::new(chat.number.to_string()).help(Some(help.into()))
}

/// `candidate` as `offer` shows it: described by why the command refuses
/// it, or left out where it lacks what the command acts on.
pub(super) fn offered(
    candidate: CompletionCandidate,
    name: String,
    offer: Option<&Offer>,
) -> Option<CompletionCandidate> {
    match offer {
        None | Some(Offer::Accepted) => Some(candidate),
        Some(Offer::Refused { reason }) => {
            Some(candidate.help(Some(format!("{name}: {reason}").into())))
        }
        Some(Offer::Lacking) => None,
    }
}

async fn chat_candidates(
    paths: &CommandPaths,
    offers: &HashMap<SpaceId, Offer>,
) -> Result<Vec<CompletionCandidate>> {
    let chats = crate::client::spaces::list(paths).await?.into_chats();
    Ok((chats.iter())
        .filter_map(|chat| {
            let kind = match chat.space_state.live() {
                false => STOPPED_CHAT,
                true => "chat",
            };
            let label = format!("{} ({kind})", chat.name);
            offered(chat_candidate(chat, kind), label, offers.get(&chat.id))
        })
        .collect())
}

pub(super) fn stopped_chat_candidates(chats: Vec<Space>) -> Vec<CompletionCandidate> {
    chats
        .iter()
        .filter(|chat| !chat.space_state.live())
        .map(|chat| chat_candidate(chat, STOPPED_CHAT))
        .collect()
}

pub(super) const STOPPED_CHAT: &str = "stopped chat";

/// The branches of the repository `directory` is in, as `git switch` takes
/// them.
/// The refs or branch names of the repository at `directory`, as `target`
/// asks; `complete` drops the names local and remote branches share.
async fn branch_candidates(directory: &Path, target: Target) -> Result<Vec<CompletionCandidate>> {
    let root = shoal_core::git::worktree_root(directory).await?;
    let names = match target {
        Target::Refs => shoal_core::git::branch::selectors(&root).await?,
        _ => {
            let names = shoal_core::git::branch::names_in_use(&root).await?;
            // A clone's `origin/HEAD` names the branch it points at, not one
            // of its own.
            (names.into_iter())
                .filter(|name| name.as_str() != "HEAD")
                .map(|name| name.to_string())
                .collect()
        }
    };
    Ok(names.into_iter().map(CompletionCandidate::new).collect())
}

fn repository_candidates(
    repos: &[crate::model::Repository],
    current: &str,
) -> Vec<CompletionCandidate> {
    let mut candidates = vec![];
    for repo in repos {
        let name = repo.display_name();
        let unique =
            repo.name.is_some() || repos.iter().filter(|r| r.display_name() == name).count() == 1;
        let target = if unique {
            name.to_owned()
        } else {
            repo.path.to_string_lossy().into_owned()
        };
        candidates.push(CompletionCandidate::new(target).help(Some(repo.source.clone().into())));
        if !current.is_empty() {
            for alternate in [
                &repo.id.to_string(),
                &repo.source,
                &repo.path.to_string_lossy().into_owned(),
            ] {
                if alternate.starts_with(current) {
                    candidates.push(
                        CompletionCandidate::new(alternate.clone())
                            .help(Some(name.to_owned().into())),
                    );
                }
            }
        }
    }
    candidates
}
