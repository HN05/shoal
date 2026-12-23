use anyhow::{Context, Result};
use shoal_daemon_base::{
    callers::{Caller, Requester},
    events,
    permitted_actions::Action,
};
use shoal_forge::{ci::approval::ApprovalRequests, transport::account::Account};
use shoal_forge_types::{
    ci::approval::RunsApproved,
    items::{
        change::ItemChange,
        link::{ItemKind, LinkKind},
        reference::{ItemInput, ItemRef},
    },
};
use shoal_protocol::{
    config::permissions::PermissionKey,
    model::Workspace,
    protocol::{ApprovedRuns, RepoTarget},
};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
    target::ForgeTarget,
};

impl Links {
    pub async fn approve_ci_runs(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        runs: ApprovedRuns,
        caller: &Caller,
    ) -> Result<RunsApproved> {
        let named = match runs.item() {
            Some(input) => forges::of_input(&self.forges, input).await?,
            None => None,
        };
        let target = (self.forge_target(daemon, target, named, Access::Change, caller)).await?;
        let workspace = target.own_place().and_then(Place::workspace);
        let workspace = workspace.as_ref();
        let forge = target.forge()?;
        let account = self.forges.account(caller.actor());
        let approved = match runs {
            ApprovedRuns::Run(input) => {
                let run = ItemRef::in_repository(forge, LinkKind::Ci, &input)?;
                let waiting = forge.waiting_run(&account, &run).await?;
                let approval = format!("approve CI run {}", waiting.url);
                authorize_approval(daemon, caller, &target, approval).await?;
                let url = forge
                    .approve_waiting(&account, waiting)
                    .await
                    .with_context(|| format!("could not approve CI run {run}"))?;
                self.record_approval(workspace, LinkKind::Ci, &url).await?;
                vec![url]
            }
            ApprovedRuns::Pr(pr) => {
                (self.approve_pr_runs(daemon, &target, &account, pr, caller)).await?
            }
        };
        Ok(RunsApproved { approved })
    }

    async fn approve_pr_runs(
        &self,
        daemon: &dyn Daemon,
        target: &ForgeTarget,
        account: &Account,
        pr: Option<ItemInput>,
        caller: &Caller,
    ) -> Result<Vec<String>> {
        let (forge, place) = (target.forge()?, target.own_place());
        let space = place.and_then(Place::space_id);
        let pull = (self.named_or_linked(pr, space, forge, ItemKind::Pr)).await?;
        let (number, url) = (pull.pull()?, pull.to_string());
        let waiting = forge
            .pr_waiting_runs(account, number)
            .await
            .with_context(|| format!("could not approve the CI runs of {url}"))?;
        let runs: Vec<String> = waiting.iter().map(|run| run.url.to_string()).collect();
        let approval = format!("approve the CI runs of {url} waiting: {}", runs.join(", "));
        authorize_approval(daemon, caller, target, approval).await?;
        let (approved, result) = forge.approve_runs(account, &waiting).await;
        if !approved.is_empty() {
            let workspace = place.and_then(Place::workspace);
            (self.record_approval(workspace.as_ref(), LinkKind::Pr, &url)).await?;
        }
        result.with_context(|| {
            format!(
                "could not approve every waiting CI run of {url}; {} of {} approved",
                approved.len(),
                waiting.len()
            )
        })?;
        Ok(approved)
    }

    async fn record_approval(
        &self,
        workspace: Option<&Workspace>,
        kind: LinkKind,
        url: &str,
    ) -> Result<()> {
        let Some(workspace) = workspace else {
            return Ok(());
        };
        let (id, url) = (workspace.id.clone(), url.to_owned());
        self.store
            .write(move |db| events::record_item(db, &id, kind, &url, ItemChange::Approve))
            .await
    }
}

async fn authorize_approval(
    daemon: &dyn Daemon,
    caller: &Caller,
    target: &ForgeTarget,
    approval: String,
) -> Result<()> {
    let Some(place) = target.own_place() else {
        return Ok(());
    };
    let action = Action::new(PermissionKey::CiApprove, approval)
        .in_repository(place.repository_id().clone());
    daemon.permissions().authorize_action(caller, action).await
}
