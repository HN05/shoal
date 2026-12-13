//! Rerunning and cancelling the CI jobs on a PR's current head.
use anyhow::{Context, Result};
use shoal_daemon_base::{callers::Caller, events};
use shoal_forge::ci::{CiRequests, checks::validate_check_name};
use shoal_forge_types::{
    ci::{CiActed, CiAction},
    items::{link::ItemKind, reference::ItemInput},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::RepoTarget;

use crate::{
    Links,
    daemon::Daemon,
    place::{Access, Place},
};

impl Links {
    /// Rerun the failed, or cancel the running, `checks` of a PR in the
    /// `target` repository, or every such CI job when none is named.
    pub async fn ci_action(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        item: Option<ItemInput>,
        action: CiAction,
        checks: Vec<String>,
        caller: &Caller,
    ) -> Result<CiActed> {
        for check in &checks {
            validate_check_name(check)?;
        }
        let acted = self.target_item(daemon, target, item, ItemKind::Pr, Access::Change, caller);
        let (target, pull) = acted.await?;
        let account = self.target_account(&target, Access::Change, caller);
        let (forge, number, url) = (target.forge()?, pull.pull()?, pull.to_string());
        let plan = forge
            .plan_ci(&account, number, action, &checks)
            .await
            .with_context(|| format!("could not {action} checks of {url}"))?;
        let (sent, result) = forge.post_ci(&account, &plan.endpoints).await;
        if sent > 0 {
            self.poll_history.changed_checks(pull);
            if let Some(workspace) = target.own_place().and_then(Place::workspace) {
                self.record_ci_action(&workspace.id, &url, action).await?;
            }
        }
        result.with_context(|| {
            format!(
                "could not {action} every check of {url}; {sent} of {} requests succeeded",
                plan.endpoints.len()
            )
        })?;
        forge.ensure_restarts(&account, &plan.restarts).await?;
        Ok(CiActed {
            url,
            action,
            checks: plan.checks,
        })
    }

    async fn record_ci_action(&self, id: &SpaceId, url: &str, action: CiAction) -> Result<()> {
        let (id, url) = (id.to_owned(), url.to_owned());
        self.store
            .write(move |db| events::record_item(db, &id, ItemKind::Pr, &url, action.into()))
            .await
    }
}
