use std::collections::HashMap;

use anyhow::Result;

use crate::{
    ci::run_view::RunViewRequests,
    hosts::HostTypes,
    items::{item::ItemRequests, reference::ReferenceRequests},
    repo::default_branch::DefaultBranchRequests,
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    ci::run_action::Run,
    items::{item::ItemState, link::ItemKind, reference::ItemRef},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clearance {
    Cleared(String),
    Open,
}

type Workflow = (String, Option<String>);

type Newest = Result<(String, Option<Run>), String>;

#[derive(Debug, Default)]
pub struct NewestRuns(HashMap<Workflow, Newest>);

/// `docs/design/progress.md` says when each blocker clears.
pub async fn clearance(
    item: &ItemRef,
    hosts: &impl HostTypes,
    account: &Account,
    newest: &mut NewestRuns,
) -> Result<Clearance> {
    let forge = item.forge(hosts).await?;
    match item.kind().item() {
        Some(kind) => {
            let current = forge.read(account, kind, item.number().get()).await?;
            Ok(item_clearance(kind, current.item.state))
        }
        None => forge.run_clearance(account, item, newest).await,
    }
}

fn item_clearance(kind: ItemKind, state: ItemState) -> Clearance {
    match (kind, state) {
        (_, ItemState::Open) => Clearance::Open,
        (ItemKind::Pr, ItemState::Merged) => Clearance::Cleared("it merged".into()),
        _ => Clearance::Cleared("it closed".into()),
    }
}

#[shoal_forge_derive::extension(pub(crate) ClearanceRequests)]
impl ForgeRepo {
    async fn run_clearance(
        &self,
        account: &Account,
        run: &ItemRef,
        newest: &mut NewestRuns,
    ) -> Result<Clearance> {
        let run = self.view_run(account, run).await?;
        if run.passed() {
            return Ok(Clearance::Cleared("it passed".into()));
        }
        let key = (self.repository_url(), run.workflow.clone());
        if !newest.0.contains_key(&key) {
            let found = self
                .newest_on_default_branch(account, run.workflow.as_deref())
                .await;
            newest
                .0
                .insert(key.clone(), found.map_err(|error| format!("{error:#}")));
        }
        match &newest.0[&key] {
            Ok((branch, later)) => Ok(later_run_clearance(&run, branch, later.as_ref())),
            Err(error) => anyhow::bail!("{error}"),
        }
    }

    async fn newest_on_default_branch(
        &self,
        account: &Account,
        workflow: Option<&str>,
    ) -> Result<(String, Option<Run>)> {
        let branch = self.default_branch(account).await?;
        let run = self.newest_finished_run(account, workflow, &branch).await?;
        Ok((branch, run))
    }
}

fn later_run_clearance(run: &Run, branch: &str, later: Option<&Run>) -> Clearance {
    match later {
        Some(later) if later.passed() && later.started_after(run) => {
            let at = (later.commit.as_ref())
                .map_or_else(String::new, |commit| format!(" at {}", commit.short()));
            Clearance::Cleared(format!("run {} passed on {branch}{at}", later.url))
        }
        _ => Clearance::Open,
    }
}

#[cfg(test)]
mod tests;
