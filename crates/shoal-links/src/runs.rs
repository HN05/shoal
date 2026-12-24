pub mod place;
pub mod reach;

use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::{
    capability::CapabilityRequests,
    ci::{
        checks::CheckRequests,
        run::{NewRun, RunRequests},
        run_action::RunActionRequests,
        run_view::{RunViewRequests, validate_filter},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::{
        CiAction,
        checks::CheckLog,
        run::StartedRun,
        run_action::{Run, RunActed},
        run_view::{JobRef, RunFilter, RunJob},
    },
    items::{
        link::{ItemKind, LinkKind},
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{LinkedItem, Relation},
    protocol::{RepoTarget, RunsOf},
};

use crate::{
    Links,
    daemon::Daemon,
    forges,
    place::{Access, Place},
    runs::place::RunPlace,
    space::LinkSpace,
};

impl Links {
    pub async fn start_ci_run(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        workflow: Option<String>,
        branch: Option<String>,
        inputs: BTreeMap<String, String>,
        caller: &Caller,
    ) -> Result<StartedRun> {
        let placed = self.workflow_place(daemon, target, workflow, caller);
        let (place, workflow, linked) = placed.await?;
        let branch = place.run_branch(branch.or(linked)).await?;
        (self.ensure_run_branch_in_reach(daemon, caller, &place, Some(&branch))).await?;
        let run = NewRun {
            workflow,
            branch,
            inputs,
        };
        if let Some(id) = place.space_id() {
            // Refuse before the run starts what would refuse its link after.
            self.ensure_links_accepted(id).await?;
        }
        let mut started = (place.forge().start_run(&place.account, &run).await)
            .with_context(|| format!("could not start a CI run on {}", run.branch))?;
        if let Some(id) = place.space_id() {
            (self.link_started(id, place.forge(), &mut started)).await;
        }
        Ok(started)
    }

    async fn ensure_links_accepted(&self, id: &SpaceId) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        self.store
            .read(move |db| records.spaces().ensure_accepts_links(db, &id))
            .await
    }

    /// The run has started whatever happens here, so a failure to link it is
    /// a warning, which keeps a retry from starting another run.
    async fn link_started(
        self: &Arc<Self>,
        id: &SpaceId,
        forge: &ForgeRepo,
        started: &mut StartedRun,
    ) {
        let Some(item) = started_link(forge, started) else {
            return;
        };
        let url = item.url.clone();
        match self.record_items(id, vec![(Relation::Opened, item)]).await {
            Ok(()) => started.linked = true,
            Err(error) => started.warnings.push(format!(
                "could not link {url}: {error:#}; link it with shoal link {url} opened"
            )),
        }
    }

    pub async fn ci_run_action(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: ItemInput,
        action: CiAction,
        failed: bool,
        caller: &Caller,
    ) -> Result<RunActed> {
        let named = self.named_run(daemon, target, &input, Access::Change, caller);
        let (place, run) = named.await?;
        let (forge, account) = (place.forge(), &place.account);
        let run = forge
            .find_run(account, &run, action)
            .await
            .with_context(|| format!("could not {action} CI run {run}"))?;
        if !caller.acts_on_any_run() {
            let branch = forge.run_branch(account, &run).await?;
            let reach = self.ensure_run_branch_in_reach(daemon, caller, &place, branch.as_deref());
            reach.await?;
        }
        let acted = forge.act_on_run(account, &run, action, failed).await;
        if let Some(commit) = run.pull_head.as_ref().or(run.commit.as_ref()) {
            self.poll_history.changed_commit(forge, commit);
        }
        let acted = acted.with_context(|| format!("could not {action} {}", run.url))?;
        if action == CiAction::Cancel {
            forge.confirm_cancel(account, &run).await?;
        }
        Ok(acted)
    }

    pub async fn view_ci_run(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: ItemInput,
        caller: &Caller,
    ) -> Result<Run> {
        (self.read_run(daemon, target, &input, Access::Read, caller)).await
    }

    pub async fn launch_run(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: &ItemInput,
        caller: &Caller,
    ) -> Result<Run> {
        (self.read_run(daemon, target, input, Access::Change, caller)).await
    }

    async fn read_run(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: &ItemInput,
        access: Access,
        caller: &Caller,
    ) -> Result<Run> {
        let named = self.named_run(daemon, target, input, access, caller);
        let (place, run) = named.await?;
        place
            .forge()
            .view_run(&place.account, &run)
            .await
            .with_context(|| format!("could not read CI run {run}"))
    }

    pub async fn ci_run_jobs(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: ItemInput,
        caller: &Caller,
    ) -> Result<Vec<RunJob>> {
        let named = self.named_run(daemon, target, &input, Access::Read, caller);
        let (place, run) = named.await?;
        place
            .forge()
            .run_jobs(&place.account, &run)
            .await
            .with_context(|| format!("could not read the jobs of CI run {run}"))
    }

    pub async fn ci_run_job_log(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: ItemInput,
        job: JobRef,
        caller: &Caller,
    ) -> Result<CheckLog> {
        let named = self.named_run(daemon, target, &input, Access::Read, caller);
        let (place, run) = named.await?;
        place
            .forge()
            .run_job_log(&place.account, &run, &job)
            .await
            .with_context(|| format!("could not read a job log of CI run {run}"))
    }

    pub async fn list_ci_runs(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        of: RunsOf,
        mut filter: RunFilter,
        caller: &Caller,
    ) -> Result<Vec<Run>> {
        validate_filter(&filter)?;
        ensure!(
            of == RunsOf::Branch || filter.branch.is_none(),
            "list the runs of a branch, of a PR or of every branch, only one"
        );
        let named = match &of {
            RunsOf::Pull(pr) => forges::of_input(&self.forges, pr).await?,
            RunsOf::Branch | RunsOf::EveryBranch => None,
        };
        let place = (self.run_place(daemon, target, named, Access::Read, caller)).await?;
        place.forge().require(Capability::ReadRuns)?;
        let pull = match of {
            RunsOf::EveryBranch => None,
            RunsOf::Pull(pr) => Some(ItemRef::in_repository(place.forge(), LinkKind::Pr, &pr)?),
            RunsOf::Branch => self.narrow_to_branch(&place, &mut filter).await?,
        };
        if let Some(pull) = pull {
            narrow_to_pull(&place, &pull, &mut filter).await?;
        }
        (place.forge().list_runs(&place.account, &filter))
            .await
            .context("could not list CI runs")
    }

    async fn narrow_to_branch(
        &self,
        place: &RunPlace,
        filter: &mut RunFilter,
    ) -> Result<Option<ItemRef>> {
        let chat = (place.target.own_place())
            .and_then(Place::space)
            .filter(|space| space.worktree().is_none());
        if let (None, Some(chat)) = (&filter.branch, chat)
            && let Some(pull) = self.linked_pr(&chat.id).await?
        {
            return Ok(Some(pull));
        }
        filter.branch = Some(place.run_branch(filter.branch.take()).await?);
        Ok(None)
    }

    async fn linked_pr(&self, id: &SpaceId) -> Result<Option<ItemRef>> {
        let prs = crate::linked::assigned_items(&self.store.state(), id, Some(ItemKind::Pr))?;
        match prs.as_slice() {
            [] => Ok(None),
            [pull] => Ok(Some(pull.clone())),
            _ => bail!("several PRs are linked; pass --pr or --branch"),
        }
    }

    pub(crate) async fn linked_run(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        input: &ItemInput,
        caller: &Caller,
    ) -> Result<LinkedItem> {
        let target = space.item_context().into();
        let linked = self.named_run(daemon, &target, input, Access::Change, caller);
        let (place, url) = linked.await?;
        let run = (place.forge().view_run(&place.account, &url).await)
            .with_context(|| format!("could not read CI run {url}"))?;
        Ok(LinkedItem {
            url,
            title: run.workflow,
        })
    }
}

async fn narrow_to_pull(place: &RunPlace, pull: &ItemRef, filter: &mut RunFilter) -> Result<()> {
    let head = (place.forge().pull_head(&place.account, pull).await)
        .with_context(|| format!("could not read the head of {pull}"))?;
    filter.commit = Some(head);
    Ok(())
}

fn started_link(forge: &ForgeRepo, started: &StartedRun) -> Option<LinkedItem> {
    if !forge.supports(Capability::ReadRuns) {
        return None;
    }
    let url = ItemRef::parse_kind(LinkKind::Ci, started.url.as_deref()?).ok()?;
    Some(LinkedItem {
        url,
        title: started.workflow.clone(),
    })
}

#[cfg(test)]
mod tests;
