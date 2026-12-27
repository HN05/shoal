use crate::items::{link::LinkKind, reference::ItemRef};
use shoal_refs::CommitId;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ForgeRepo,
    numbers::{JobId, PullNumber, RunId},
};

mod labels;
pub use labels::JobLabels;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingJob {
    pub handle: String,
    /// Grows with each job the forge queues.
    pub id: JobId,
    pub run: RunId,
    pub name: String,
    pub labels: JobLabels,
}

impl WaitingJob {
    /// Whether `other` is this job or an attempt of it. A run may hold two
    /// jobs of one name that ask for different labels.
    pub fn reruns(&self, other: &Self) -> bool {
        self.run == other.run && self.name == other.name && self.labels == other.labels
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Pull { number: PullNumber },
    Branch(String),
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobRun {
    pub url: ItemRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    pub commit: CommitId,
    pub trigger: Trigger,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Whether it runs a fork's code, which no branch of this repository
    /// holds, where the forge says. Only a run just read from the forge
    /// says; a stored one reads as none.
    #[serde(skip)]
    pub fork: bool,
}

impl JobRun {
    pub fn pull(&self) -> Option<PullNumber> {
        match self.trigger {
            Trigger::Pull { number } => Some(number),
            Trigger::Branch(_) | Trigger::Other => None,
        }
    }

    pub fn pull_item(&self) -> Result<Option<ItemRef>> {
        (self.pull())
            .map(|number| ItemRef::numbered(self.url.repository(), LinkKind::Pr, number.get()))
            .transpose()
    }

    pub fn superseded_by(&self, head: &CommitId) -> bool {
        self.commit != *head
    }
}

impl ForgeRepo {
    pub fn run_page(&self, id: RunId) -> Result<ItemRef> {
        ItemRef::numbered(self, LinkKind::Ci, id.get())
    }

    pub fn instance_url(&self) -> String {
        format!("{}://{}", self.web_scheme, self.host)
    }
}
