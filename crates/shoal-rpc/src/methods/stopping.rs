//! Stopping a space's agents and commands, which keeps their sessions for
//! `shoal resume`, and stopping the processes a space runs untracked.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, stopping};
use shoal_protocol::{
    model::{Space, StoppedSpace},
    processes::{Selection, Stopped},
    protocol::{ErrorCode, QueuedLaunches, UntrackedProcesses},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
const STOP_ERRORS: &[ErrorCode] = &[
    ErrorCode::NotFound,
    ErrorCode::ScopeDenied,
    ErrorCode::UnprovenStop,
];

/// The spaces that stopping every space takes, as `shoal stop --all` does.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Targets {}

impl Declaration for Targets {
    const NAME: &'static str = "shoal/spaces/stop_targets";
    const CLIENT: Option<&'static str> = Some("shoal_client::stopping::targets");
    const EFFECT: Effect = Effect::Read;
    type Result = Vec<Space>;
}

impl Method for Targets {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Space>> {
        stopping::targets(&context.daemon).await
    }
}

/// Refuse now what stopping the space `space`, else the caller's own,
/// would refuse, so that stopping several checks each before any stops.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckStop {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for CheckStop {
    const NAME: &'static str = "shoal/spaces/check_stop";
    const CLIENT: Option<&'static str> = Some("shoal_client::stopping::check");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for CheckStop {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        stopping::check(space).send(&context.daemon).await
    }
}

/// Stop the agents and commands of the space `space`, else the caller's
/// own, keeping their sessions, cancel its queued launches and stop its
/// untracked processes other than this session and what started it. A
/// space's agent stops only spaces below its own. It refuses with
/// `unproven_stop` while an execution may still run, until the caller
/// checks it ended and passes `acknowledge_unproven`. It stops no space
/// below this one.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub acknowledge_unproven: bool,
}

impl Declaration for Stop {
    const NAME: &'static str = "shoal/spaces/stop";
    const CLIENT: Option<&'static str> = Some("shoal_client::stopping::stop_space");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = STOP_ERRORS;
    type Result = StoppedSpace;
}

impl Method for Stop {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<StoppedSpace> {
        let space = current::own_space(context, self.space).await?;
        let processes = UntrackedProcesses::Stop {
            requester: Some(std::process::id()),
        };
        let stopping = stopping::stop_space(
            space,
            self.acknowledge_unproven,
            QueuedLaunches::Cancel,
            processes,
        );
        stopping.send(&context.daemon).await
    }
}

/// Stop the untracked processes of the space `space`, else the caller's
/// own, that `selection` takes: all of them, or only those left behind
/// after their parent exited. This session and what started it go on.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StopProcesses {
    pub selection: Selection,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for StopProcesses {
    const NAME: &'static str = "shoal/spaces/stop_processes";
    const CLIENT: Option<&'static str> = Some("shoal_client::stopping::stop_processes");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Stopped;
}

impl Method for StopProcesses {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Stopped> {
        let space = current::own_space(context, self.space).await?;
        let stopping = stopping::stop_processes(space, self.selection, Some(std::process::id()));
        stopping.send(&context.daemon).await
    }
}
