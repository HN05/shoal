use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_client::{connection::Daemon, spaces};
use shoal_protocol::{
    entities::{Members, Page, Resolved},
    model::Space,
    protocol::ErrorCode,
    reach::Question,
    space_names::SpaceSelector,
    status::{ReportedStatus, SpaceStatus, StatusAnswer},
};
use shoal_selectors::{Current, Query, Selector};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the spaces on this machine the caller reads, or with `question`
/// `control` those it controls, its own first, workspaces and chats alike.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub question: Option<Question>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/spaces/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::list");
    const EFFECT: Effect = Effect::Read;
    type Result = Vec<Space>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Space>> {
        let question = self.question.unwrap_or(Question::Read);
        Ok(spaces::list(&context.daemon, question).await?.0)
    }
}

/// Inspect a space: its links, agents, leases and assignment, from the
/// machine that runs it, or what that machine last reported while it is
/// offline.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// The space, such as `s12`.
    pub space: SpaceSelector,
}

/// A space's status, as its machine reports it now or last did.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StatusReply {
    Live {
        status: Box<SpaceStatus>,
    },
    /// What its machine last reported, while that machine is offline.
    Reported {
        status: Box<ReportedStatus>,
    },
}

impl Declaration for Status {
    const NAME: &'static str = "shoal/spaces/status";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::status");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = StatusReply;
}

impl Method for Status {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<StatusReply> {
        let space = current::space(context, self.space).await?;
        Ok(match spaces::status(space).send(&context.daemon).await? {
            StatusAnswer::Live(status) => StatusReply::Live { status },
            StatusAnswer::Reported(status) => StatusReply::Reported { status },
        })
    }
}

/// Resolve one selector, such as `s12/t3` or `pr42`, to the entity it names
/// that the caller reads.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resolve {
    pub selector: Selector,
    /// The space whose items a selector without an owner names; else the
    /// caller's own.
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Resolve {
    const NAME: &'static str = "shoal/spaces/resolve";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::resolve");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("selector");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Resolved;
}

impl Method for Resolve {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Resolved> {
        let space = current::optional_space(context, self.space).await?;
        spaces::resolve(&context.daemon, self.selector, space).await
    }
}

/// Resolve a selector of what the client's working directory is in: `.`
/// for its innermost space, `..` for that space's parent, `s.`, `r.` for
/// its repository, `m.` for its machine or `pr.` for its PR.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveCurrent {
    pub current: Current,
}

impl Declaration for ResolveCurrent {
    const NAME: &'static str = "shoal/spaces/resolve_current";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::resolve_current");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("current");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Resolved;
}

impl Method for ResolveCurrent {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Resolved> {
        current::resolved(context, self.current).await
    }
}

/// Resolve a page of what several selectors name together, such as
/// `s12/t:open` and `pr`, each entity once.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveSet {
    pub selectors: Vec<Query>,
    /// The space whose items a selector without an owner names; else the
    /// caller's own.
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// The most members the page holds.
    #[serde(default)]
    pub limit: Option<u32>,
    /// The member after which the page starts, as the previous page's
    /// `next` gives it.
    #[serde(default)]
    pub after: Option<Selector>,
}

impl Declaration for ResolveSet {
    const NAME: &'static str = "shoal/spaces/resolve_set";
    const CLIENT: Option<&'static str> = Some("shoal_client::spaces::resolve_set");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("selectors");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Members;
}

impl Method for ResolveSet {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Members> {
        let page = Page {
            limit: self.limit,
            after: self.after,
        };
        let space = current::optional_space(context, self.space).await?;
        spaces::resolve_set(&context.daemon, self.selectors, space, page).await
    }
}
