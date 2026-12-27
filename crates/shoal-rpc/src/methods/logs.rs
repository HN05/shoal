//! Reading the log of a space, or Shoal's own.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, log};
use shoal_protocol::{
    log::{LogEntry, LogFilter},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// The newest `limit` entries of the log of the space `space`, such as
/// `s12` or `s.` for the caller's own, else of Shoal's own log, oldest
/// first. `filter` `all` shows every event rather than the entries `shoal
/// log` shows. A removed space is named by its last name until its events
/// expire.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default = "entries")]
    pub filter: LogFilter,
    #[serde(default = "newest")]
    pub limit: u32,
}

fn entries() -> LogFilter {
    LogFilter::Entries
}

fn newest() -> u32 {
    50
}

impl Declaration for Read {
    const NAME: &'static str = "shoal/log/read";
    const CLIENT: Option<&'static str> = Some("shoal_client::log::log");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<LogEntry>;
}

impl Method for Read {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<LogEntry>> {
        let space = current::optional_space(context, self.space).await?;
        log::log(&context.daemon, space, self.filter, self.limit).await
    }
}
