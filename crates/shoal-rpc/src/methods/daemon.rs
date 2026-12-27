//! What this machine's daemon reports of itself: its status, its slow units
//! of work and its change log.
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{change_log, connection, connection::Daemon, slow_units};
use shoal_protocol::{
    change_log::{Entry, EntryClass, EntryQuery, RecordLine, Sequence},
    protocol::{DaemonStatus, ErrorCode},
    slow_units::SlowUnit,
    space_names::SpaceSelector,
    time::UnixTime,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::ScopeDenied];

/// The daemon's release, process and the machine it runs on.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Status {}

impl Declaration for Status {
    const NAME: &'static str = "shoal/daemon/status";
    const CLIENT: Option<&'static str> = Some("shoal_client::connection::status");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = DaemonStatus;
}

impl Method for Status {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<DaemonStatus> {
        (connection::status(&context.daemon).await?).context("the daemon stopped answering")
    }
}

/// The units of work that took long on the joined machine `machine` names
/// by its number, name or ID, else on this one, which ended at or after
/// `since`, newest first, as far as the caller's scope reaches.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlowUnits {
    #[serde(default)]
    pub since: Option<UnixTime>,
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for SlowUnits {
    const NAME: &'static str = "shoal/daemon/slow_units";
    const CLIENT: Option<&'static str> = Some("shoal_client::slow_units::slow_units");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<SlowUnit>;
}

impl Method for SlowUnits {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<SlowUnit>> {
        let machine = current::machine(self.machine);
        slow_units::slow_units(&context.daemon, self.since, machine).await
    }
}

/// Up to `limit` entries of this machine's change log after the sequence
/// number `after`, oldest first, only of the space `space` or the class
/// `class` when given. The next page starts after the last entry's
/// sequence. A removed space is named by its ID. The `read_store`
/// permission governs it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeLog {
    #[serde(default = "start")]
    pub after: Sequence,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub class: Option<EntryClass>,
    #[serde(default = "page")]
    pub limit: u32,
}

fn start() -> Sequence {
    Sequence::START
}

fn page() -> u32 {
    100
}

impl Declaration for ChangeLog {
    const NAME: &'static str = "shoal/daemon/change_log";
    const CLIENT: Option<&'static str> = Some("shoal_client::change_log::entries");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Entry>;
}

impl Method for ChangeLog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Entry>> {
        let query = EntryQuery {
            after: self.after,
            space: current::optional_space(context, self.space).await?,
            class: self.class,
            limit: self.limit,
        };
        change_log::entries(&context.daemon, query).await
    }
}

/// Every record this machine's store holds in memory, after the sequence
/// of the log's last entry whose change it holds. The `read_store`
/// permission governs it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Records {}

impl Declaration for Records {
    const NAME: &'static str = "shoal/daemon/records";
    const CLIENT: Option<&'static str> = Some("shoal_client::change_log::records");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<RecordLine>;
}

impl Method for Records {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<RecordLine>> {
        change_log::records(&context.daemon).await
    }
}
