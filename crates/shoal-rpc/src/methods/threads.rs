use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{
    code::NewCodeRef,
    files::NewFile,
    item_numbers::ItemNumber,
    protocol::ErrorCode,
    reviews::Severity,
    space_names::SpaceSelector,
    surfaces::Surface,
    threads::{
        Answer, Listing, NewPost, OutcomeKind, Resolving, Thread, ThreadKind, ThreadNumber,
        ThreadOpening, ThreadState,
    },
};

use super::selectors::{EditSelector, ThreadSelector};

pub mod following;
pub mod holding;
pub mod reacting;
pub mod roles;
pub mod switching;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    failures::{Refused, SessionCode},
    files,
    session::Context,
};

/// List the threads of a space, else those of the spaces the caller
/// controls.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// Open threads unless given.
    #[serde(default)]
    pub state: Option<ThreadState>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/threads/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::list");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Listing;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Listing> {
        let state = self.state.unwrap_or(ThreadState::Open);
        let space = current::optional_space(context, self.space).await?;
        threads::list(&context.daemon, space, state).await
    }
}

/// Read the inbox: the open threads that wait for the user.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Inbox {}

impl Declaration for Inbox {
    const NAME: &'static str = "shoal/threads/inbox";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::for_user");
    const EFFECT: Effect = Effect::Read;
    type Result = Listing;
}

impl Method for Inbox {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Listing> {
        threads::for_user(&context.daemon).await
    }
}

/// Read a thread with its posts and the edits made for it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    pub thread: ThreadSelector,
}

impl Declaration for Show {
    const NAME: &'static str = "shoal/threads/show";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::show");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Show {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        threads::show(&context.daemon, self.thread.0).await
    }
}

/// Open a thread with the space `to`, else with the caller's coordinator,
/// such as a request on code with `kind` `request` and `code`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub name: String,
    /// The opening post; without it or `code`, the thread opens empty.
    #[serde(default)]
    pub body: Option<String>,
    /// The code the opening post points at.
    #[serde(default)]
    pub code: Vec<NewCodeRef>,
    /// How much a finding of the caller's pending review matters.
    #[serde(default)]
    pub severity: Option<FindingSeverity>,
    /// A question unless given, or a comment of the caller's pending
    /// review of `to`.
    #[serde(default)]
    pub kind: Option<ThreadKind>,
    #[serde(default)]
    pub to: Option<SpaceSelector>,
    /// The space the caller opens it as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Open {
    const NAME: &'static str = "shoal/threads/open";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::open");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("to");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Open {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let opening = ThreadOpening {
            name: self.name,
            body: self.body,
            code: self.code,
            severity: self.severity.map(Severity::from),
        };
        let to = current::optional_space(context, self.to).await?;
        let from = current::optional_space(context, self.from).await?;
        let opened = threads::open(opening, self.kind, to, from, current::written_in(context));
        Ok(*opened.send(&context.daemon).await?)
    }
}

/// Post in a thread: text, and optionally the code, edits and files it
/// points at, a surface for the other side to answer, or an answer to the
/// other side's latest surface.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub thread: ThreadSelector,
    pub text: String,
    #[serde(default)]
    pub code: Vec<NewCodeRef>,
    /// Files attached by path, a relative one from the client's working
    /// directory.
    #[serde(default)]
    pub attach: Vec<NewFile>,
    /// The edits the post points at; a bare number names one of the
    /// caller's own space.
    #[serde(default)]
    pub edits: Vec<EditSelector>,
    #[serde(default)]
    pub offer: Option<Offer>,
    #[serde(default)]
    pub answer: Option<Answer>,
    /// The space the caller posts as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Post {
    const NAME: &'static str = "shoal/threads/post";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::post");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Post {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let post = NewPost {
            text: self.text,
            ui: self.offer.map(Surface::from),
            answer: self.answer,
        };
        let attachments = files::attached(context, self.attach)?;
        let edits = self.edits.into_iter().map(|edit| edit.0).collect();
        let thread = self.thread.0;
        let from = current::optional_space(context, self.from).await?;
        let daemon = &context.daemon;
        threads::post(
            daemon,
            thread,
            None,
            post,
            attachments,
            self.code,
            edits,
            from,
            current::written_in(context),
        )
        .await
    }
}

/// What a post offers the other side to answer.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Offer {
    /// An A2UI surface.
    Surface { surface: Surface },
    /// One button for each choice, numbered from 1, marking the one
    /// `recommend` names by its number or text, for `reason`.
    Choices {
        choices: Vec<String>,
        #[serde(default)]
        recommend: Option<String>,
        #[serde(default)]
        reason: Option<String>,
    },
}

impl From<Offer> for Surface {
    fn from(offer: Offer) -> Self {
        match offer {
            Offer::Surface { surface } => surface,
            Offer::Choices {
                choices,
                recommend,
                reason,
            } => Surface::choices(&choices, recommend.as_deref(), reason.as_deref()),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    Blocker,
    ShouldFix,
    Nit,
}

impl From<FindingSeverity> for Severity {
    fn from(severity: FindingSeverity) -> Self {
        match severity {
            FindingSeverity::Blocker => Self::Blocker,
            FindingSeverity::ShouldFix => Self::ShouldFix,
            FindingSeverity::Nit => Self::Nit,
        }
    }
}

/// How a resolve settles a thread.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Answered,
    Done,
    Fixed,
    FalsePositive,
    WontFix,
    Deferred,
    Duplicate,
    Withdrawn,
}

impl From<Outcome> for OutcomeKind {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Answered => Self::Answered,
            Outcome::Done => Self::Done,
            Outcome::Fixed => Self::Fixed,
            Outcome::FalsePositive => Self::FalsePositive,
            Outcome::WontFix => Self::WontFix,
            Outcome::Deferred => Self::Deferred,
            Outcome::Duplicate => Self::Duplicate,
            Outcome::Withdrawn => Self::Withdrawn,
        }
    }
}

/// Resolve a thread the caller opened, or one it holds as a review finding.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resolve {
    pub thread: ThreadSelector,
    pub outcome: Outcome,
    /// Why, which `false_positive` and `wont_fix` require.
    #[serde(default)]
    pub reason: Option<String>,
    /// The issue a `deferred` finding moves to.
    #[serde(default)]
    pub issue: Option<String>,
    /// The thread a `duplicate` repeats.
    #[serde(default)]
    pub of: Option<ThreadSelector>,
    /// The space the caller resolves it as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Resolve {
    const NAME: &'static str = "shoal/threads/resolve";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::resolve");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Resolve {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let resolving = Resolving {
            outcome: Some(self.outcome.into()),
            of: self.of.map(|of| of.0),
            reason: self.reason,
            issue: self.issue,
        };
        let from = current::optional_space(context, self.from).await?;
        let daemon = &context.daemon;
        threads::resolve(daemon, self.thread.0, None, resolving, from).await
    }
}

/// Wait until the other side posts after the post `after`, or the thread
/// is resolved; the thread then.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AwaitPost {
    /// The thread with its space, such as `s12/t3`.
    pub thread: ThreadSelector,
    /// The ID of the post to wait past.
    pub after: i64,
}

impl Declaration for AwaitPost {
    const NAME: &'static str = "shoal/threads/await_post";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::await_post");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for AwaitPost {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let number = full(self.thread)?;
        let space = SpaceSelector::Number(number.space);
        threads::await_post(
            &context.daemon,
            &space,
            number.item,
            self.after,
            None,
            false,
        )
        .await
    }
}

/// The thread `selector` names with its space, which a method that names
/// the space by the thread requires.
fn full(selector: ThreadSelector) -> anyhow::Result<ItemNumber> {
    match selector.0 {
        ThreadNumber::Full(number) => Ok(number),
        ThreadNumber::Own(_) => Err(Refused {
            code: SessionCode::InvalidTarget,
            message: "name the thread with its space, such as s12/t3".into(),
        }
        .into()),
    }
}

#[cfg(test)]
mod tests;
