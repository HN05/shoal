use shoal_ids::space_ids::SpaceId;

use super::{Model, Removing};
use crate::{
    effects::{DaemonEffect, Effect},
    removals::Removal,
    writes::Write,
};

impl Model {
    /// Ask what removing `space` takes, unless its removal is on its way.
    pub(super) fn check_removal(&mut self, space: SpaceId) -> Vec<Effect> {
        if self.replica.space(&space).is_none() || self.writes.removes(&space) {
            return Vec::new();
        }
        self.ui.removal = Some(Removing::Checking(space.clone()));
        vec![Effect::Daemon(DaemonEffect::CheckRemoval { space })]
    }

    /// Take the daemon's answer for `space` while the user still waits for
    /// it: an answer for a removal they left, or for another space they
    /// asked about since, changes nothing.
    pub(super) fn removal_checked(
        &mut self,
        space: &SpaceId,
        result: Result<Box<Removal>, String>,
    ) {
        if self.ui.removal != Some(Removing::Checking(space.clone())) {
            return;
        }
        match result {
            Ok(removal) => self.ui.removal = Some(Removing::Confirming(*removal)),
            Err(reason) => {
                self.ui.removal = None;
                self.ui.notify("Thread not removed", reason, None);
            }
        }
    }

    pub(super) fn confirm_removal(&mut self) -> Vec<Effect> {
        let Some(Removing::Confirming(removal)) = self.ui.removal.clone() else {
            return Vec::new();
        };
        self.ui.removal = None;
        let remove = Write::Remove {
            space: removal.space,
            unsaved: removal.unsaved,
            pooled: removal.pooled,
        };
        self.issue(remove).1
    }
}
