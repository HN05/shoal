//! Removing a space, which acts only on the plan its check returned, so it
//! deletes no kind of unsaved work and takes no space below that the caller
//! did not see.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_client::{connection::Daemon, removal};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::pool::PoolAnswer,
    protocol::ErrorCode,
    removal::{ConfirmedWork, RemovalChecked, RemovalResult, SpaceRemovalCheck},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
const REMOVE_ERRORS: &[ErrorCode] = &[
    ErrorCode::NotFound,
    ErrorCode::ScopeDenied,
    ErrorCode::UnsavedWork,
];

/// What removing a space takes, for `shoal/spaces/remove`: its unsaved work
/// and the spaces below it, or only its start while it waits in the hub's
/// pool; the space `space`, else the caller's own. With `include_changes`,
/// the check lists the changed files.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRemoval {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub include_changes: bool,
}

/// The removal a check allows: of the space `space`, deleting only the
/// unsaved work and taking only the spaces below that `confirmed` names.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemovalPlan {
    pub space: SpaceId,
    pub confirmed: ConfirmedWork,
}

/// What a removal takes, with the plan to pass to `shoal/spaces/remove`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlannedRemoval {
    Space {
        check: Box<SpaceRemovalCheck>,
        plan: RemovalPlan,
    },
    /// A start that waits in the hub's pool, which loses nothing.
    Pooled {
        pooled: Box<PoolAnswer>,
        plan: RemovalPlan,
    },
}

impl Declaration for PlanRemoval {
    const NAME: &'static str = "shoal/spaces/plan_removal";
    const CLIENT: Option<&'static str> = Some("shoal_client::removal::check");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PlannedRemoval;
}

impl Method for PlanRemoval {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PlannedRemoval> {
        let space = current::own_space(context, self.space).await?;
        let checking = removal::check(space, self.include_changes);
        Ok(match checking.send(&context.daemon).await? {
            RemovalChecked::Space(check) => {
                let plan = RemovalPlan {
                    space: check.space.id.clone(),
                    confirmed: ConfirmedWork::confirming(&check),
                };
                PlannedRemoval::Space { check, plan }
            }
            RemovalChecked::Pooled(pooled) => {
                let plan = RemovalPlan {
                    space: pooled.space.space.id.clone(),
                    confirmed: ConfirmedWork::taking(Vec::new()),
                };
                PlannedRemoval::Pooled { pooled, plan }
            }
        })
    }
}

/// Remove a space as `plan` from `shoal/spaces/plan_removal` allows,
/// stopping its agent; a space's agent removes only spaces below its own. It refuses once the space has a kind of unsaved work
/// the plan did not show: uncommitted files when the check showed none, or
/// other commits on a detached HEAD. Files written after a check that showed
/// some go with them. With `wait`, return once it is gone, else once nothing but a
/// change made meanwhile or a failing step can keep it, which reaches the
/// caller's agent or the user's notifications later.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    pub plan: RemovalPlan,
    #[serde(default)]
    pub wait: bool,
}

/// How far a removal got before it returned.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Removed {
    Finished {
        removal: RemovalResult,
    },
    /// It goes on in the background.
    Started {},
}

impl Declaration for Remove {
    const NAME: &'static str = "shoal/spaces/remove";
    const CLIENT: Option<&'static str> = Some("shoal_client::removal::remove");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("plan");
    const ERRORS: &'static [ErrorCode] = REMOVE_ERRORS;
    type Result = Removed;
}

impl Method for Remove {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Removed> {
        let RemovalPlan { space, confirmed } = self.plan;
        let space = SpaceSelector::Id(space);
        let unsaved = confirmed.into();
        Ok(match self.wait {
            true => Removed::Finished {
                removal: removal::remove(&context.daemon, space, unsaved).await?,
            },
            false => {
                removal::start(&context.daemon, space, unsaved).await?;
                Removed::Started {}
            }
        })
    }
}
