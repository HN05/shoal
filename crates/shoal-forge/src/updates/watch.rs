use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use shoal_time::UnixTime;

use super::{Edited, Snapshot, held::HeldPasses};
use shoal_forge_types::items::item::ItemState;
use shoal_forge_types::updates::{SnapshotState, Update, UpdateKind};

#[derive(Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WatchRecord {
    #[serde(flatten)]
    pub snapshot: Snapshot,
    #[serde(skip)]
    pub pending: Vec<Update>,
    /// Comments and reviews the workspace changed through Shoal that no poll
    /// has seen change yet.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    authored: BTreeSet<String>,
    /// Observations that started by then cannot show the workspace's own
    /// change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own_change_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "HeldPasses::is_empty")]
    held: HeldPasses,
}

impl WatchRecord {
    pub fn with_state(mut self, state: Option<SnapshotState>) -> Self {
        self.snapshot.state = state;
        self
    }

    pub fn kept(&self) -> Self {
        Self {
            snapshot: self.snapshot.kept(),
            pending: Vec::new(),
            ..self.clone()
        }
    }

    /// What the item's discussion and details show then is history, which
    /// `shoal view` shows. Changes to its condition since the watch last read
    /// it are reported, and of the updates not yet acknowledged only those of
    /// its condition stay.
    pub fn start_from(&mut self, mut snapshot: Snapshot, url: &str, read_at: UnixTime) {
        snapshot.normalize(&self.snapshot, UnixTime::now());
        self.discount_own_changes(&mut snapshot, read_at);
        self.pending.retain(|update| of_condition(update.kind));
        let mut condition = self.snapshot.changes(&snapshot, url);
        condition.retain(|update| of_condition(update.kind));
        (self.pending).extend(one_delivery(self.held.deliver(&snapshot, condition)));
        self.snapshot = snapshot;
    }

    pub fn has_read(&self) -> bool {
        !self.snapshot.before_first_read()
    }

    /// Updates still pending are reported again instead, and the cursor stays
    /// until they are acknowledged.
    pub fn observe(
        &mut self,
        mut snapshot: Snapshot,
        url: &str,
        observed_at: UnixTime,
    ) -> Vec<Update> {
        if !self.pending.is_empty() {
            return self.pending.clone();
        }
        snapshot.normalize(&self.snapshot, UnixTime::now());
        self.discount_own_changes(&mut snapshot, observed_at);
        let changes = self.snapshot.changes(&snapshot, url);
        self.pending = one_delivery(self.held.deliver(&snapshot, changes));
        self.snapshot = snapshot;
        self.pending.clone()
    }

    fn discount_own_changes(&mut self, snapshot: &mut Snapshot, observed_at: UnixTime) {
        self.snapshot.adopt_authored(snapshot, &mut self.authored);
        // A poll that started by the agent's own change may have read the item
        // before it.
        if self.own_change_at.is_some_and(|at| observed_at <= at) {
            snapshot.adopt_state(self.snapshot.state());
            snapshot.adopt_details(&self.snapshot);
        } else {
            self.own_change_at = None;
        }
    }

    /// What the poll read may show the change before its record does, so it
    /// reports none of the item's details or state as changed.
    pub fn own_change_running(&mut self, observed_at: UnixTime) {
        self.own_change_at = self.own_change_at.max(Some(observed_at));
    }

    pub fn adopt_own_change(
        &mut self,
        authored: Vec<String>,
        state: Option<ItemState>,
        edited: &Edited,
    ) {
        self.authored.extend(authored);
        if let Some(state) = state {
            self.snapshot.adopt_state(Some(state.into()));
            self.own_change_at = Some(UnixTime::now());
        }
        if !edited.is_empty() {
            self.snapshot.adopt_edited(edited);
            self.own_change_at = Some(UnixTime::now());
        }
    }
}

fn of_condition(kind: UpdateKind) -> bool {
    !matches!(kind, UpdateKind::Comment | UpdateKind::Edited)
}

fn one_delivery(mut updates: Vec<Update>) -> Vec<Update> {
    let delivery = uuid::Uuid::new_v4().to_string();
    for update in &mut updates {
        update.delivery.clone_from(&delivery);
    }
    updates
}

#[cfg(test)]
mod tests;
