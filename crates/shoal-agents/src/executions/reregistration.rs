//! A running execution's wrapper registers again after continuing from the
//! installed binary: it gets a new plan and records what its registration
//! records.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Write;

use shoal_core::ai::SkillDirectory;

use crate::Agents;
use crate::config::repo::Cache;
use crate::daemon::{Daemon, Records};
use crate::executions::homes::Home;
use crate::executions::homes::Provisions;
use crate::model::ExecutionPlan;
use crate::places::ExecutionPlace;

impl Agents {
    /// The plan of execution `id` of the space `space_id` for its wrapper,
    /// which registers again where it runs now, at `place`, in `tier`, with
    /// the skill directory its agent's tool reads under it. What the plan
    /// takes from the space is read again, as for a new execution.
    pub async fn reregister_execution(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        space_id: &SpaceId,
        tier: shoal_protocol::executions::Tier,
        place: Option<ExecutionPlace>,
    ) -> Result<(ExecutionPlan, Option<SkillDirectory>)> {
        let home = self.execution_home(daemon, space_id).await?;
        // A place's ownership moves only once no close claims it.
        let unclosed = crate::places::place_claim(place.iter().map(|place| &place.origin));
        let (home, scope_token, provisions) = {
            let id = id.to_owned();
            let (caches, records) = (home.caches(), self.records.clone());
            self.claims
                .write_unclaimed(unclosed, move |tx| {
                    let (scope_token, provisions) =
                        register_again(tx, &id, &home, place, &*records, &caches)?;
                    Ok((home, scope_token, provisions))
                })
                .await?
        };
        let Provisions { ports, directories } = provisions;
        let environment = home.environment(&ports, &directories);
        let skills = match self.agent_name(id).await {
            Some(agent) => {
                self.install_python().await;
                (self.install_skills_in(daemon, &agent, &home, &environment)).await
            }
            None => None,
        };
        let plan = ExecutionPlan {
            id: id.to_owned(),
            space: home.plan_space(),
            scope_token,
            setup_cmd: None,
            copy_ignored: None,
            ports,
            environment,
            merge: None,
            reports_signals: false,
            tier,
        };
        Ok((plan, skills))
    }
}

/// Record `place` for execution `id` and read its scope token and what its
/// plan takes from `home`, in one transaction, as
/// [`Manager::persist_execution`] does for a new one.
fn register_again(
    tx: &Write<'_>,
    id: &ExecutionId,
    home: &Home,
    place: Option<ExecutionPlace>,
    records: &dyn Records,
    caches: &BTreeMap<String, Cache>,
) -> Result<(ScopeToken, Provisions)> {
    // Only commands, which may reattach, keep their token.
    let scope_token = (super::registrations::get(&tx.state(), id).scope_token)
        .context("the execution cannot register again")?;
    if let Some(place) = &place {
        crate::places::record_execution_place(tx, id, home.id(), place)?;
    }
    let claim = crate::cache_claims::of_execution(&tx.state(), id);
    let provisions = home.provide(&tx.state(), records, (caches, claim.as_ref()))?;
    Ok((scope_token, provisions))
}
