//! A repository's own labels, each acting where [`current::repo_target`]
//! finds from `space` and `repository`. A change that waits for approval
//! fails with `approval_pending` and the request.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, forge_reads, items};
use shoal_protocol::{
    approvals::Undecided,
    forge::conventions::labels::{
        Label,
        change::{LabelColor, LabelEdit, NewLabel},
        deletion::DeletionPlan,
    },
    links::label::{DeletionStep, LabelChange, LabelDeletion, LabelOutcome, PlannedDeletion},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The repository's labels.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/labels/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::labels");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Label>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Label>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        forge_reads::labels(&context.daemon, target).await
    }
}

/// Create the label `name`; with `exclusive`, an issue or PR takes one
/// label of its scope at a time.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Create {
    pub name: String,
    #[serde(default)]
    pub color: LabelColor,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub exclusive: Option<bool>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Create {
    const NAME: &'static str = "shoal/labels/create";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::change_label");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Label;
}

impl Method for Create {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Label> {
        let label = NewLabel {
            name: self.name,
            color: self.color,
            description: self.description,
            exclusive: self.exclusive,
        };
        let change = LabelChange::Create(label);
        changed(context, self.space, self.repository, change).await
    }
}

/// Edit the label `label`: rename it to `name`, or change its `color`,
/// `description` or exclusivity.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub label: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<LabelColor>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub exclusive: Option<bool>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Edit {
    const NAME: &'static str = "shoal/labels/edit";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::change_label");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Label;
}

impl Method for Edit {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Label> {
        let edit = LabelEdit {
            name: self.name,
            color: self.color,
            description: self.description,
            exclusive: self.exclusive,
        };
        let change = LabelChange::Edit {
            name: self.label,
            edit,
        };
        changed(context, self.space, self.repository, change).await
    }
}

/// The label as `change` leaves it in the repository the parameters name.
async fn changed<D: Daemon>(
    context: &Context<D>,
    space: Option<SpaceSelector>,
    repository: Option<String>,
    change: LabelChange,
) -> anyhow::Result<Label> {
    let target = current::repo_target(context, space, repository, None).await?;
    match items::change_label(target, change)
        .send(&context.daemon)
        .await?
    {
        LabelOutcome::Changed(changed) => Ok(changed.label),
        LabelOutcome::Proposed(proposed) => Err(Undecided(proposed.proposed).into()),
    }
}

/// What deleting the label `name` removes, which `shoal/labels/delete`
/// takes to delete it. Where label changes need approval, it proposes the
/// deletion instead and fails with `approval_pending`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanDeletion {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for PlanDeletion {
    const NAME: &'static str = "shoal/labels/plan_deletion";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::delete_label");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PlannedDeletion;
}

impl Method for PlanDeletion {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PlannedDeletion> {
        let step = DeletionStep::Plan { name: self.name };
        deletion(context, self.space, self.repository, step).await
    }
}

/// Delete the label while it and its uses are as `plan`, from
/// `shoal/labels/plan_deletion`, read them; closed issues and PRs lose it
/// too.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    pub plan: DeletionPlan,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Delete {
    const NAME: &'static str = "shoal/labels/delete";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::delete_label");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PlannedDeletion;
}

impl Method for Delete {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PlannedDeletion> {
        let step = DeletionStep::Confirm { plan: self.plan };
        deletion(context, self.space, self.repository, step).await
    }
}

/// The plan or deletion `step` takes in the repository the parameters
/// name.
async fn deletion<D: Daemon>(
    context: &Context<D>,
    space: Option<SpaceSelector>,
    repository: Option<String>,
    step: DeletionStep,
) -> anyhow::Result<PlannedDeletion> {
    let target = current::repo_target(context, space, repository, None).await?;
    match items::delete_label(target, step)
        .send(&context.daemon)
        .await?
    {
        LabelDeletion::Planned(planned) | LabelDeletion::Deleted(planned) => Ok(planned),
        LabelDeletion::Proposed(proposed) => Err(Undecided(proposed.proposed).into()),
    }
}
