use anyhow::{Context, Result};
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_refs::CommitId;

use crate::{
    agent::Agent,
    config::{Effective, gate::GateRules},
    daemon::Daemon,
    forge::items::link::ItemKind,
    git, log,
    model::{Repository, Space},
};
use crate::{
    prompt,
    subject::{self, Subject},
};
use shoal_forge::conventions;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::{ApprovalRequest, Specification};

#[derive(Debug)]
pub(super) struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the gate's configuration names no agent it can run")
    }
}

const COMMIT_LIMIT: usize = 50;

pub(super) struct Case {
    pub space: SpaceId,
    pub repository: Repository,
    pub settings: Effective,
    pub agent: Agent,
    pub fallback: Option<Agent>,
    pub rules: GateRules,
    pub subject: Subject,
    pub action: String,
    pub opening: String,
    pub items: Vec<String>,
    pub worktree: Option<std::path::PathBuf>,
    pub head: Option<CommitId>,
    pub base: Option<CommitId>,
    pub warnings: Vec<String>,
}

pub(super) async fn case(
    daemon: &dyn Daemon,
    forges: &ForgeAccess,
    request: &ApprovalRequest,
) -> Result<Case> {
    let space = daemon.spaces().space(&request.space_id).await?;
    let repository_id = (request.repository_id.as_ref())
        .or(space.repository_id())
        .context("the request names no registered repository")?
        .clone();
    let repository = daemon.repositories().repository(&repository_id).await?;
    // The checkout's config, which the requesting agent cannot write.
    let settings = (daemon.settings().repository_settings(&repository_id).await)
        .map_err(|error| error.context(Unavailable))?;
    let (agent, fallback) = gate_agents(&settings).map_err(|error| error.context(Unavailable))?;
    let rules = settings.gate.rules(&request.governing());
    let workspace = space.worktree();
    let branch = workspace.and_then(|workspace| workspace.branch());
    let subject = Subject::in_space(request, &space).await;
    let items = items(daemon, &space).await;
    let opening = prompt::opening(
        &rules,
        &prompt::Space {
            number: space.number,
            name: space.name.as_str(),
            kind: &space.label(),
            mode: space.mode.as_ref().map(|mode| mode.as_str()),
            branch: branch.map(|branch| branch.as_str()),
            items: &items,
        },
    );
    let base = match workspace {
        Some(_) => daemon.worktrees().diff_base(&space.id).await.ok(),
        None => None,
    };
    let warnings = warnings(forges, request, &repository, &settings).await;
    Ok(Case {
        space: request.space_id.clone(),
        action: subject::action(request),
        worktree: workspace.map(|workspace| workspace.path.clone()),
        head: bound_commit(request),
        repository,
        settings,
        agent,
        fallback,
        rules,
        subject,
        opening,
        items,
        base,
        warnings,
    })
}

async fn items(daemon: &dyn Daemon, space: &Space) -> Vec<String> {
    let viewed = match daemon.links().view_items(&space.id).await {
        Ok(viewed) => viewed,
        Err(error) => {
            log!("the gate's view of {}: {error:#}", &space.name);
            return Vec::new();
        }
    };
    let relation = |url: &crate::forge::items::reference::ItemRef| {
        let item = viewed.items.iter().find(|item| item.url == *url);
        let relations = item.map(|item| &item.relations).into_iter().flatten();
        relations
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    (viewed.views.iter())
        .filter_map(|view| {
            let details = view.details.as_ref()?;
            Some(prompt::item(&relation(&view.url), details, &view.url))
        })
        .collect()
}

async fn warnings(
    forges: &ForgeAccess,
    request: &ApprovalRequest,
    repository: &Repository,
    settings: &Effective,
) -> Vec<String> {
    let (kind, labels, body, required) = match &request.specification {
        Specification::Pull(pull) => (
            ItemKind::Pr,
            &pull.pull.labels,
            &pull.pull.body,
            &settings.pr.required_labels,
        ),
        Specification::Issue(issue) if issue.repository.is_none() => (
            ItemKind::Issue,
            &issue.issue.labels,
            &issue.issue.body,
            &settings.issue.required_labels,
        ),
        _ => return Vec::new(),
    };
    match forges.checkout_forge(repository).await {
        Ok(forge) => {
            let path = &repository.path;
            conventions::proposal_warnings(&forge, path, kind, labels, body, required)
        }
        Err(error) => {
            log!(
                "the gate's warnings for {}: {error:#}",
                request.number.approval()
            );
            Vec::new()
        }
    }
}

/// Leaves out the commits of the change's base and of `seen`, so a rebase
/// onto newer base commits brings none of them.
pub(super) async fn commits(case: &Case, seen: Option<&str>) -> Option<String> {
    let (worktree, head) = (case.worktree.as_ref()?, case.head.as_ref()?);
    let base = case.base.as_ref().map(CommitId::as_str);
    let excluded: Vec<&str> = seen.into_iter().chain(base).collect();
    let log = git::log_stat(worktree, head.as_str(), &excluded, COMMIT_LIMIT).await;
    match log {
        Ok(log) => Some(log),
        Err(error) => {
            log!("the gate's commits for {head}: {error:#}");
            None
        }
    }
}

/// The gate's agent, `gate.agent` else the first profile of the gate's
/// tiers that can be the gate, and the next such profile of the tiers,
/// which decides once more when the first fails. The gate's tiers are
/// `[gate] ranking`, else `[agents]`'s.
fn gate_agents(settings: &Effective) -> Result<(Agent, Option<Agent>)> {
    let own = settings
        .gate
        .ranking
        .clone()
        .filter(|tiers| !tiers.is_empty());
    let tiers = own.unwrap_or_else(|| settings.agent_tiers());
    let mut able = (tiers.agents()).filter(|agent| settings.check_gate_agent(agent).is_ok());
    let agent = match settings.gate.agent.clone() {
        Some(agent) => agent,
        None => (able.next().cloned()).context(
            "no gate agent: set gate.agent, gate.ranking, agents.ranking or agents.default",
        )?,
    };
    settings.check_gate_agent(&agent)?;
    let fallback = able.find(|fallback| **fallback != agent).cloned();
    Ok((agent, fallback))
}

fn bound_commit(request: &ApprovalRequest) -> Option<CommitId> {
    match &request.specification {
        Specification::Push(push) => push.commit.clone(),
        Specification::Pull(pull) => Some(pull.commit.clone()),
        Specification::Merge(merge) => Some(merge.head.clone()),
        Specification::Unmerge(unmerge) => Some(unmerge.source.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
