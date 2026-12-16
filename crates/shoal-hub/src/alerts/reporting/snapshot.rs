use std::collections::{BTreeMap, BTreeSet};

use shoal_daemon_base::alerts::{
    self, numbering,
    reporting::{self, Change},
};
use shoal_protocol::{
    alerts::Alert,
    hub::alerts::{AlertNumbering, AlertsReport, UsersAlerts},
};
use shoal_store::{State, watches::Changes};

#[derive(Default)]
pub(super) struct Snapshot {
    kept: BTreeSet<i64>,
    unread: BTreeSet<i64>,
    unconfirmed: BTreeSet<i64>,
    spares: Option<Vec<i64>>,
    users: BTreeMap<i64, Alert>,
}

impl Snapshot {
    pub(super) fn read(state: &State, machine: String) -> Self {
        let mut snapshot = Self {
            spares: numbering::spare_pool(state).map(<[_]>::to_vec),
            unconfirmed: numbering::unconfirmed(state).into_iter().collect(),
            ..Self::default()
        };
        for kept in alerts::every(state) {
            snapshot.kept.insert(kept.id);
            if !kept.read {
                snapshot.unread.insert(kept.id);
            }
            if kept.recipient().is_none() {
                let mut alert = alerts::shown_alert(state, kept);
                alert.files_kept_on(&machine);
                snapshot.users.insert(kept.id, alert);
            }
        }
        snapshot
    }

    pub(super) fn whole(&self) -> UsersAlerts {
        UsersAlerts::Whole(self.users.values().cloned().collect())
    }

    pub(super) fn numbers(&self) -> AlertsReport {
        let Some(spares) = &self.spares else {
            return AlertsReport {
                unconfirmed: self.kept.iter().copied().collect(),
                ..Default::default()
            };
        };
        AlertsReport {
            spares: spares
                .iter()
                .copied()
                .filter(|id| !self.kept.contains(id))
                .collect(),
            unconfirmed: self.unconfirmed.iter().copied().collect(),
            held: self.unread.difference(&self.unconfirmed).copied().collect(),
            users: None,
        }
    }

    pub(super) fn acknowledge(&mut self, answer: &AlertNumbering) {
        let mut spares = answer.spares.clone();
        spares.sort_unstable();
        spares.dedup();
        self.spares = Some(spares);
        for id in &answer.confirmed {
            self.unconfirmed.remove(id);
        }
    }

    pub(super) fn acknowledged(&self, state: &State, changes: &Changes) -> bool {
        let Changes::Keys(keys) = changes else {
            return false;
        };
        keys.iter()
            .all(|(kind, key)| match reporting::change(kind, key) {
                Some(Change::Spares) => numbering::spare_pool(state) == self.spares.as_deref(),
                Some(Change::Confirmation(id)) => {
                    reporting::awaits_confirmation(state, id) == self.unconfirmed.contains(&id)
                }
                _ => false,
            })
    }

    pub(super) fn update(
        &mut self,
        state: &State,
        machine: String,
        changes: Changes,
    ) -> UsersAlerts {
        if matches!(changes, Changes::Keys(keys) if keys.is_empty()) {
            return UsersAlerts::Changes {
                changed: vec![],
                removed: vec![],
            };
        }
        let previous = std::mem::replace(self, Self::read(state, machine));
        let changed = self
            .users
            .iter()
            .filter(|(id, alert)| previous.users.get(id) != Some(alert))
            .map(|(_, alert)| alert.clone())
            .collect();
        let removed = previous
            .users
            .keys()
            .filter(|id| !self.users.contains_key(id))
            .copied()
            .collect();
        UsersAlerts::Changes { changed, removed }
    }
}
