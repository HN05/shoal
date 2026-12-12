use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use crate::PlaceName;

mod place;
pub use place::open_place;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PlaceHandoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PlacePlan {
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_name: Option<PlaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_entry: Option<QueueEntryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<PlaceHandoff>,
    /// A file the worker removes once it runs, by which the process that
    /// opened the place learns that the place ran its command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran: Option<std::path::PathBuf>,
}

impl PlacePlan {
    pub fn new(space: &SpaceId, entry: Option<&QueueEntryId>) -> Self {
        Self {
            space: space.clone(),
            place_name: None,
            queue_entry: entry.cloned(),
            handoff: None,
            ran: None,
        }
    }

    pub fn report_running(&self) {
        if let Some(ran) = &self.ran {
            let _ = std::fs::remove_file(ran);
        }
    }

    fn label(&self, space: &crate::model::Space) -> String {
        match (&self.place_name, space.to_workspace()) {
            (Some(place), Some(workspace)) => {
                place.render(workspace.branch_or_name(), &workspace.name)
            }
            _ => space.name.to_string(),
        }
    }
}

#[cfg(test)]
mod tests;
