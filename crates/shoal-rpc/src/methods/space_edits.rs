//! Changing a space: its name, priority, labels and agent settings, its
//! place in the tree and the other spaces' worktrees it reads.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, output::spaces::SpaceEdit, spaces};
use shoal_protocol::{
    agent_tiers::AgentSettingsChange,
    labels,
    model::{Reads, Reparented},
    priority::Priority,
    protocol::{ErrorCode, SpaceChange},
    space_names::{SpaceName, SpaceSelector},
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Rename a space, set its priority, add or remove its labels, or change
/// its own agent settings; the space `space`, else the caller's own. Its
/// blockers change through `shoal/progress/add_blocker` and
/// `remove_blocker`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Set {
    #[serde(default)]
    pub name: Option<SpaceName>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub add_labels: Vec<String>,
    #[serde(default)]
    pub remove_labels: Vec<String>,
    #[serde(default)]
    pub agent_settings: AgentSettingsChange,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Set {
    const NAME: &'static str = "shoal/spaces/set";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::set_space");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SpaceEdit;
}

impl Method for Set {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SpaceEdit> {
        let change = SpaceChange {
            labels: labels::Change {
                add: self.add_labels.into_iter().collect(),
                remove: self.remove_labels.into_iter().collect(),
            },
            name: self.name,
            priority: self.priority,
            agent_settings: self.agent_settings,
            ..SpaceChange::default()
        };
        if change == SpaceChange::default() {
            return Err(current::invalid(
                "give a name, priority, labels or agent settings to change".to_owned(),
            ));
        }
        let space = current::own_space(context, self.space).await?;
        let set = spaces::set_space(space, change);
        let updated = set.send(&context.daemon).await?;
        Ok(SpaceEdit::new(updated, self.priority))
    }
}

/// Move the space `space`, with the spaces below it, below `parent`, or to
/// the top level for space `0`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reparent {
    pub space: SpaceSelector,
    pub parent: SpaceSelector,
}

impl Declaration for Reparent {
    const NAME: &'static str = "shoal/spaces/reparent";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::reparent_space");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Reparented;
}

impl Method for Reparent {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Reparented> {
        let space = current::space(context, self.space).await?;
        let parent = current::space(context, self.parent).await?;
        let reparented = spaces::reparent_space(space, parent);
        Ok(*reparented.send(&context.daemon).await?)
    }
}

/// Let the space `space`, else the caller's own, read the worktrees of
/// `spaces`, so it sees their changes while they work.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub spaces: Vec<SpaceSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Read {
    const NAME: &'static str = "shoal/spaces/read";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::read");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("spaces");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Reads;
}

impl Method for Read {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Reads> {
        let (reader, reads) = reading(context, self.space, self.spaces).await?;
        spaces::read(reader, reads).send(&context.daemon).await
    }
}

/// Stop the space `space`, else the caller's own, reading the worktrees of
/// `spaces`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unread {
    pub spaces: Vec<SpaceSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Unread {
    const NAME: &'static str = "shoal/spaces/unread";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::unread");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("spaces");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Reads;
}

impl Method for Unread {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Reads> {
        let (reader, reads) = reading(context, self.space, self.spaces).await?;
        spaces::unread(reader, reads).send(&context.daemon).await
    }
}

/// The reading space and the spaces it names, each resolved where the
/// client runs.
async fn reading<D: Daemon>(
    context: &Context<D>,
    reader: Option<SpaceSelector>,
    named: Vec<SpaceSelector>,
) -> anyhow::Result<(SpaceSelector, Vec<SpaceSelector>)> {
    let reader = current::own_space(context, reader).await?;
    let mut reads = Vec::with_capacity(named.len());
    for space in named {
        reads.push(current::space(context, space).await?);
    }
    Ok((reader, reads))
}
