use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::{
    profile::{Kind, Tally},
    time::UnixTime,
};

pub const THRESHOLD: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    Request,
    Answer,
    Refresh,
    Pass,
    Event,
}

impl UnitKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Answer => "answer",
            Self::Refresh => "refresh",
            Self::Pass => "pass",
            Self::Event => "event",
        }
    }
}

impl std::fmt::Display for UnitKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SlowUnit {
    pub ended: UnixTime,
    pub kind: UnitKind,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// How long it took. A unit that keeps its connection open counts only
    /// its steps.
    pub total_ms: f64,
    pub kinds: Vec<KindTime>,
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
    pub source: String,
    pub ms: f64,
}

impl SlowUnit {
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

fn ms(time: Duration) -> f64 {
    (time.as_secs_f64() * 10_000.0).round() / 10.0
}
