use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    forge::{items::reference::ItemRef, numbers::JobId},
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
