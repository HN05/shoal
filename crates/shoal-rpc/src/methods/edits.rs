use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, edits};
use shoal_protocol::{
    edits::{Edit, EditDiff, EditNumber},
    protocol::{EditFilter, ErrorCode},
    space_names::SpaceSelector,
};

use super::selectors::{EditSelector, ThreadSelector};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the edits Shoal attributed in a space's worktree, the latest
/// first, with the agent, command or person that made each and the thread
/// it was for.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The space whose edits to list; else the caller's own.
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// Only the edits made for this thread.
    #[serde(default)]
    pub thread: Option<ThreadSelector>,
    /// With `thread`, only the edits since its post of this number,
    /// counted from 1.
    #[serde(default)]
    pub since: Option<u32>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/edits/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::edits::list");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let filter = EditFilter {
            space: current::optional_space(context, self.space).await?,
            thread: self.thread.map(|thread| thread.0),
            since: self.since,
        };
        edits::list(&context.daemon, filter).await
    }
}

/// The edits of a space as `list` filters them, each with the lines it
/// removed and added.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Diffs {
    /// The space whose edits to read; else the caller's own.
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// Only the edits made for this thread.
    #[serde(default)]
    pub thread: Option<ThreadSelector>,
    /// With `thread`, only the edits since its post of this number,
    /// counted from 1.
    #[serde(default)]
    pub since: Option<u32>,
}

impl Declaration for Diffs {
    const NAME: &'static str = "shoal/edits/diffs";
    const CLIENT: Option<&'static str> = Some("shoal_client::edits::diffs");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<EditDiff>;
}

impl Method for Diffs {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<EditDiff>> {
        let filter = EditFilter {
            space: current::optional_space(context, self.space).await?,
            thread: self.thread.map(|thread| thread.0),
            since: self.since,
        };
        edits::diffs(&context.daemon, filter).await
    }
}

/// Make edits the caller's own, for the thread `thread` when given. A bare
/// number names an edit of the space `space`, else of the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub edits: Vec<EditSelector>,
    #[serde(default)]
    pub thread: Option<ThreadSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Claim {
    const NAME: &'static str = "shoal/edits/claim";
    const CLIENT: Option<&'static str> = Some("shoal_client::edits::claim");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("edits");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for Claim {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let (edits, space) = edits_of(context, self.edits, self.space).await?;
        let thread = self.thread.map(|thread| thread.0);
        edits::claim(&context.daemon, space, edits, thread).await
    }
}

/// Make edits someone else's, for no thread. A bare number names an edit
/// of the space `space`, else of the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unclaim {
    pub edits: Vec<EditSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Unclaim {
    const NAME: &'static str = "shoal/edits/unclaim";
    const CLIENT: Option<&'static str> = Some("shoal_client::edits::unclaim");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("edits");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for Unclaim {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let (edits, space) = edits_of(context, self.edits, self.space).await?;
        edits::unclaim(&context.daemon, space, edits).await
    }
}

/// The edits `edits` names, and the space a bare number names an edit of:
/// `space`, else the caller's own; none without a bare number.
pub(crate) async fn edits_of<D: Daemon>(
    context: &Context<D>,
    edits: Vec<EditSelector>,
    space: Option<SpaceSelector>,
) -> anyhow::Result<(Vec<EditNumber>, Option<SpaceSelector>)> {
    let edits: Vec<EditNumber> = edits.into_iter().map(|edit| edit.0).collect();
    let bare = (edits.iter()).any(|edit| matches!(edit, EditNumber::Own(_)));
    let space = match (space, bare) {
        (Some(space), _) => Some(current::space(context, space).await?),
        (None, true) => Some(current::own_space(context, None).await?),
        (None, false) => None,
    };
    Ok((edits, space))
}
