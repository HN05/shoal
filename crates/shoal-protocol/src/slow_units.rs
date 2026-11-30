//! The daemon's slow record: the units of work that took longer than its
//! threshold, with where their time went. `docs/design/daemon.md` says what
//! a unit is.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::{
    profile::{Kind, Tally},
    time::UnixTime,
};

/// A unit of work longer than this is slow.
pub const THRESHOLD: Duration = Duration::from_millis(100);

/// What kind of work a unit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    /// A request the daemon answered.
    Request,
    /// A call on the hub link that the daemon answered.
    Answer,
    /// A subscription's refresh after the state it follows changed.
    Refresh,
    /// A pass of a background loop, such as a cleanup sweep.
    Pass,
}

impl UnitKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Answer => "answer",
            Self::Refresh => "refresh",
            Self::Pass => "pass",
        }
    }
}

impl std::fmt::Display for UnitKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A slow unit of work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SlowUnit {
    pub ended: UnixTime,
    pub kind: UnitKind,
    /// What it did, such as a request's or a pass's name.
    pub subject: String,
    /// The space it acted for, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// How long it took. A unit that keeps its connection open counts only
    /// its steps.
    pub total_ms: f64,
    /// The time its steps took per kind, for each kind it took.
    pub kinds: Vec<KindTime>,
    /// Its slowest steps, the slowest first.
    pub steps: Vec<SlowStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KindTime {
    pub kind: Kind,
    pub ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SlowStep {
    pub kind: Kind,
    /// The source line of a store operation, a gate's name, or a command or
    /// call.
    pub source: String,
    pub ms: f64,
}

impl SlowUnit {
    /// The record of a unit of `kind` that took `total` with `tally`.
    pub fn new(
        kind: UnitKind,
        subject: String,
        space: Option<SpaceId>,
        total: Duration,
        tally: &Tally,
    ) -> Self {
        let kinds = (Kind::ALL.into_iter())
            .map(|kind| (kind, tally.total(kind)))
            .filter(|(_, time)| !time.is_zero())
            .map(|(kind, time)| KindTime { kind, ms: ms(time) })
            .collect();
        let steps = (tally.slowest().into_iter())
            .map(|step| SlowStep {
                kind: step.kind,
                source: step.source.to_string(),
                ms: ms(step.elapsed),
            })
            .collect();
        Self {
            ended: UnixTime::now(),
            kind,
            subject,
            space,
            total_ms: ms(total),
            kinds,
            steps,
        }
    }
}

/// `time` in milliseconds, to a tenth.
fn ms(time: Duration) -> f64 {
    (time.as_secs_f64() * 10_000.0).round() / 10.0
}
