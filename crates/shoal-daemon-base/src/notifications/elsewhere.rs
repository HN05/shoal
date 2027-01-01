use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::Alert,
    hub::alerts::{AlertCopies, AlertMarks},
};

#[derive(Default)]
pub(super) struct Elsewhere(BTreeMap<MemberId, BTreeMap<i64, Alert>>);

impl Elsewhere {
    pub(super) fn take(&mut self, copies: AlertCopies) {
        match copies {
            AlertCopies::Whole(alerts) => {
                self.0.clear();
                for alert in alerts {
                    let Some(machine) = alert.machine.clone() else {
                        continue;
                    };
                    self.0
                        .entry(machine.id)
                        .or_default()
                        .insert(alert.id, alert);
                }
            }
            AlertCopies::Changed {
                machine,
                changed,
                removed,
            } => {
                let kept = self.0.entry(machine).or_default();
                for id in removed {
                    kept.remove(&id);
                }
                kept.extend(changed.into_iter().map(|alert| (alert.id, alert)));
            }
            AlertCopies::Dropped { machine } => {
                self.0.remove(&machine);
            }
        }
    }

    pub(super) fn mark(&mut self, machine: &MemberId, marks: &AlertMarks) {
        let Some(kept) = self.0.get_mut(machine) else {
            return;
        };
        for marked in &marks.read {
            if let Some(alert) = kept.get_mut(&marked.id).filter(|alert| marked.is(alert)) {
                alert.read = true;
            }
        }
        for marked in &marks.deleted {
            if kept.get(&marked.id).is_some_and(|alert| marked.is(alert)) {
                kept.remove(&marked.id);
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn alerts(&self) -> impl Iterator<Item = &Alert> {
        self.0.values().flat_map(BTreeMap::values)
    }

    pub(super) fn highest(&self) -> Option<i64> {
        self.0
            .values()
            .filter_map(|kept| kept.keys().last())
            .max()
            .copied()
    }
}
