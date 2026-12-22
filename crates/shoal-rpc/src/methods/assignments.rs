use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{assignments, connection::Daemon};
use shoal_protocol::{
    assignments::Done as Finished, files::NewFile, model::Completion, protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

/// Record that a space's work is finished at its HEAD, which tells its
/// coordinator and closes its threads; the space `space`, else the
/// caller's own. Files a relative path names from the client's working
/// directory hand back what is longer than `summary`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Done {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// One line, of at most 512 bytes, saying what the work found.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub attach: Vec<NewFile>,
    /// Request cleanup even when `[cleanup.done] enabled` is false.
    #[serde(default)]
    pub cleanup: bool,
    /// Another branch has the work under new commits.
    #[serde(default)]
    pub integrated: bool,
    #[serde(default)]
    pub keep_demos: bool,
}

impl Declaration for Done {
    const NAME: &'static str = "shoal/assignments/done";
    const CLIENT: Option<&'static str> = Some("shoal_client::assignments::mark_done");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Completion;
}

impl Method for Done {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Completion> {
        let done = Finished {
            cleanup: self.cleanup,
            integrated: self.integrated,
            keep_demos: self.keep_demos,
            results: files::attached(context, self.attach)?,
            summary: self.summary,
        };
        done.check()?;
        let space = current::own_space(context, self.space).await?;
        assignments::mark_done(space, done)
            .send(&context.daemon)
            .await
    }
}

/// Withdraw a space's recorded completion and reopen the threads it
/// closed; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UndoDone {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for UndoDone {
    const NAME: &'static str = "shoal/assignments/undo_done";
    const CLIENT: Option<&'static str> = Some("shoal_client::assignments::undo_done");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Completion;
}

impl Method for UndoDone {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Completion> {
        let space = current::own_space(context, self.space).await?;
        assignments::undo_done(space).send(&context.daemon).await
    }
}
