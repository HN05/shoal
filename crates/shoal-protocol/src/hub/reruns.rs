use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    forge::{ci::runner::Trigger, items::reference::ItemRef, numbers::JobId},
    repository::OriginKey,
    time::UnixTime,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CutOffJob {
    pub run: ItemRef,
    pub job: JobId,
    pub handle: Option<String>,
    pub name: String,
    pub cut_off_by: String,
    pub stopped_at: UnixTime,
    pub source: Option<JobSource>,
}

/// What a CI job runs for, by which any machine finds its spaces that follow
/// it. None for a job a runner took unasked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobSource {
    pub origin: OriginKey,
    pub trigger: Trigger,
}

/// A CI job that Shoal cut off and has had its forge rerun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RerunJob {
    pub run: ItemRef,
    pub name: String,
    pub source: Option<JobSource>,
    pub cut_off_by: String,
    /// The machine that cut it off.
    pub machine: String,
}

impl std::fmt::Display for RerunJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            run,
            name,
            cut_off_by,
            machine,
            ..
        } = self;
        write!(
            f,
            "{name} of {run}, cut off on machine {machine} by {cut_off_by}"
        )
    }
}

impl CutOffJob {
    pub fn on_hub_clock(self, clocks: super::dark::Clocks) -> Self {
        Self {
            stopped_at: clocks.on_hub(self.stopped_at),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutOffRerun {
    Rerun,
    Unfinished,
    Settled,
    NoLogin,
}
