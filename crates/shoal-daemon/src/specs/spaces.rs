//! The replay of this crate's `specs/spaces.qnt`: its state as Rust values,
//! and each of its actions with the decision it stands for.
use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoal_core::test_support::replay::{Action, Pick, Replay};
use shoal_protocol::{
    assignments::Done,
    model::{Completion, HandedBack, Space},
};
use shoal_refs::CommitId;
use shoal_spaces::{
    follow_ups::FollowUps,
    spaces::done::decide::{self, Recorded, Request},
};

mod completion;
#[cfg(test)]
mod tests;

/// A space of the spec, by its name, such as `work`.
type Name = String;

/// The spec's variables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vars {
    pub st: State,
}

/// The spec's `State`. The regions no decided action reads or writes yet
/// stay as ITF values, which the replay only compares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct State {
    pub agent: BTreeMap<Name, Agent>,
    pub work: BTreeMap<Name, Work>,
    pub blocked: BTreeMap<Name, bool>,
    pub waiting_thread: BTreeMap<Name, bool>,
    pub closed_by_done: BTreeMap<Name, bool>,
    pub wrapper_waits: BTreeMap<Name, bool>,
    presence: Value,
    agent_at: Value,
    held: Value,
    closed_by_removal: Value,
    removal: Value,
    delivered: Value,
    saved_before_move: Value,
    detached: Value,
    prep_for_agent: Value,
    prep_stopped: Value,
    recovery_restore: Value,
    blocked_restore: Value,
    resume_on_ready: Value,
    pooled: Value,
    seed_build: Value,
    task_spaces: Value,
}

/// What `step` picks for an action's parameters. The replay reads those of
/// the actions it decides.
#[derive(Debug, Deserialize)]
pub struct Picks {
    pub s: Pick<Name>,
    pub flag: Pick<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Work {
    Open,
    /// Whether its completion requested cleanup.
    Done(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Agent {
    #[serde(rename = "NoAgent")]
    None,
    LaunchQueued,
    LaunchStarting,
    LaunchFailed,
    RestoreQueued(Carrier),
    RestoreStarting(Carrier),
    Working,
    Waiting,
    Idle,
    Restarting,
    Unknown,
    Asleep(SleepReason),
    Stopped(StopCause),
}

/// Who carries out a restore.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum Carrier {
    ByWrapper,
    ByDaemon,
    LastSession,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum SleepReason {
    SleptIdle,
    MakingRoom,
    TurnRetry,
    SleptBlocked,
    Protection,
    OutsideSignal,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tag", content = "value")]
pub enum StopCause {
    UserStop,
    OwnExit,
    CrashSignal,
    SpaceRemoved,
    MovedAway,
    WorkDone,
    RestartFailed,
    Lost,
}

/// A withdrawn completion with what its withdrawal causes.
type Withdrawn = (Completion, FollowUps);

/// The decisions the replay calls, which a test swaps for one that
/// disagrees with the spec.
#[derive(Clone, Copy)]
pub struct Decisions {
    pub completion: fn(Done, CommitId, Vec<HandedBack>, bool) -> Completion,
    pub done: fn(&Space, &Completion, Recorded, Request) -> Result<FollowUps>,
    pub undone: fn(&Space, Option<Withdrawn>, FollowUps) -> Result<Withdrawn>,
}

impl Decisions {
    pub const SHOAL: Self = Self {
        completion: decide::completion,
        done: decide::done,
        undone: decide::undone,
    };
}

/// The actions whose decisions are not pure functions yet, which #4201's
/// sub-issues make pure.
const PENDING: &[&str] = &[
    "create",
    "blockersLetPreparationGo",
    "setupEnds",
    "setupFails",
    "runSetup",
    "reserve",
    "operationEnds",
    "remove",
    "cleanupDue",
    "underCompletedDue",
    "cascade",
    "removalStopsAgent",
    "removalEnds",
    "removalFails",
    "restore",
    "restoreEnds",
    "reopenedResumes",
    "moveStarts",
    "moveStopsAgent",
    "importArrives",
    "sourceEnds",
    "sourceStays",
    "moveAborts",
    "poolStart",
    "poolClaimed",
    "claimReturned",
    "admit",
    "registers",
    "startFails",
    "turnStarts",
    "turnEnds",
    "asksUser",
    "userAnswers",
    "sleeps",
    "stopsFromOutside",
    "wakes",
    "userStops",
    "exits",
    "userResumes",
    "restartBegins",
    "restartEnds",
    "restartFails",
    "daemonCrashes",
    "wrapperReattaches",
    "earlierBoot",
    "rebootEndsAWaitingWrapper",
    "waitingWrapperReattaches",
    "blockerAdded",
    "blockersClear",
    "hold",
    "release",
    "threadOpens",
    "threadAnswered",
    "seedBuildQueues",
    "seedBuildEnds",
    "taskSpaceGoes",
];

/// Every action of the spec's `step`.
pub fn replay(decisions: Decisions) -> Replay<Vars, Picks> {
    let pending = PENDING.iter().map(|&action| (action, Action::Pending));
    Replay::new(
        [
            (
                "done",
                Action::decided(move |vars: &Vars, picks: &Picks| {
                    completion::done(decisions, &vars.st, picks).map(|st| Vars { st })
                }),
            ),
            (
                "undoDone",
                Action::decided(move |vars: &Vars, picks: &Picks| {
                    completion::undo_done(decisions, &vars.st, picks).map(|st| Vars { st })
                }),
            ),
        ]
        .into_iter()
        .chain(pending),
    )
}
