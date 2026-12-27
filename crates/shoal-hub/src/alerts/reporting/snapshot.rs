use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use shoal_daemon_base::alerts::{
    self, Kept, Received, numbering,
    reporting::{self, Change},
    sharing,
};
use shoal_protocol::{
    alerts::Alert,
    hub::alerts::{AlertNumbering, AlertsReport, UsersAlerts},
};
use shoal_store::{
    Key, State, kinds::Kind, space_files::SpaceFileKind, space_records::SpaceKind, watches::Changes,
};

type Dependency = (&'static str, Key);

#[derive(Default)]
pub(super) struct Snapshot {
    kept: BTreeSet<i64>,
    /// Those of `kept` that are copies, whose numbers another machine
    /// reports.
    copies: BTreeSet<i64>,
    /// Those this machine numbers that still need their number.
    held: BTreeSet<i64>,
    unconfirmed: BTreeSet<i64>,
    spares: Option<Vec<i64>>,
    users: BTreeMap<i64, Alert>,
    inputs: HashMap<i64, Vec<Dependency>>,
    dependents: HashMap<Dependency, HashSet<i64>>,
    machine: String,
    #[cfg(test)]
    reads: Vec<i64>,
}

impl Snapshot {
    pub(super) fn read(state: &State, machine: String) -> Self {
        let mut snapshot = Self {
            spares: numbering::spare_pool(state).map(<[_]>::to_vec),
            unconfirmed: numbering::unconfirmed(state).into_iter().collect(),
            machine,
            ..Self::default()
        };
        for kept in alerts::records(state) {
            snapshot.insert(state, kept);
        }
        snapshot
    }

    pub(super) fn whole(&self) -> UsersAlerts {
        UsersAlerts::Whole(self.users.values().cloned().collect())
    }

    pub(super) fn numbers(&self) -> AlertsReport {
        let Some(spares) = &self.spares else {
            return AlertsReport {
                unconfirmed: self.kept.difference(&self.copies).copied().collect(),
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
            held: self.held.difference(&self.unconfirmed).copied().collect(),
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

    pub(super) fn delta(
        &mut self,
        state: &State,
        machine: String,
        changes: Changes,
        quiet: bool,
    ) -> Option<UsersAlerts> {
        let previous = self.numbers();
        let users = self.update(state, machine, changes);
        let unchanged = matches!(&users, UsersAlerts::Changes { changed, removed } if changed.is_empty() && removed.is_empty());
        (quiet || !unchanged || previous != self.numbers()).then_some(users)
    }

    pub(super) fn update(
        &mut self,
        state: &State,
        machine: String,
        changes: Changes,
    ) -> UsersAlerts {
        let Changes::Keys(keys) = changes else {
            return self.rebuild(state, machine);
        };
        let ids = self.affected(state, machine, keys);
        self.refresh(state, ids)
    }

    fn rebuild(&mut self, state: &State, machine: String) -> UsersAlerts {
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

    fn affected(
        &mut self,
        state: &State,
        machine: String,
        keys: HashSet<Dependency>,
    ) -> BTreeSet<i64> {
        let mut ids = BTreeSet::new();
        if machine != self.machine {
            self.machine = machine;
            for ((kind, _), attached) in &self.dependents {
                if *kind == SpaceFileKind::NAME {
                    ids.extend(attached);
                }
            }
        }
        for (kind, key) in keys {
            match reporting::change(kind, &key) {
                Some(Change::Alert(id)) => {
                    ids.insert(id);
                }
                Some(Change::Spares) => {
                    self.spares = numbering::spare_pool(state).map(<[_]>::to_vec)
                }
                Some(Change::Confirmation(id)) => {
                    if reporting::awaits_confirmation(state, id) {
                        self.unconfirmed.insert(id);
                    } else {
                        self.unconfirmed.remove(&id);
                    }
                }
                None => ids.extend(self.dependents.get(&(kind, key)).into_iter().flatten()),
            }
        }
        ids
    }

    fn refresh(&mut self, state: &State, ids: BTreeSet<i64>) -> UsersAlerts {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for id in ids {
            let before = self.remove(id);
            #[cfg(test)]
            self.reads.push(id);
            if let Some(kept) = alerts::get(state, id) {
                self.insert(state, kept);
            }
            match self.users.get(&id) {
                Some(alert) if Some(alert) != before.as_ref() => changed.push(alert.clone()),
                None if before.is_some() => removed.push(id),
                _ => {}
            }
        }
        UsersAlerts::Changes { changed, removed }
    }

    fn remove(&mut self, id: i64) -> Option<Alert> {
        self.kept.remove(&id);
        self.copies.remove(&id);
        self.held.remove(&id);
        for key in self.inputs.remove(&id).unwrap_or_default() {
            if let Some(ids) = self.dependents.get_mut(&key) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.dependents.remove(&key);
                }
            }
        }
        self.users.remove(&id)
    }

    fn insert(&mut self, state: &State, kept: &Kept) {
        self.kept.insert(kept.id);
        if kept.is_copy() {
            self.copies.insert(kept.id);
        } else if sharing::holds_number(state, kept) {
            self.held.insert(kept.id);
        }
        let Some(users) = alerts::received(state, kept.id, None) else {
            return;
        };
        let mut alert = alerts::shown_alert(state, &users);
        alert.files_kept_on(&self.machine);
        self.users.insert(kept.id, alert);
        let inputs = dependencies(&users);
        for input in &inputs {
            self.dependents
                .entry(input.clone())
                .or_default()
                .insert(kept.id);
        }
        self.inputs.insert(kept.id, inputs);
    }
}

fn dependencies(kept: &Received<'_>) -> Vec<Dependency> {
    let space = kept
        .space_id
        .iter()
        .map(|id| (SpaceKind::NAME, Key::new(id.as_str())));
    let files = kept
        .attachments()
        .iter()
        .map(|path| (SpaceFileKind::NAME, Key::new(path.to_string_lossy())));
    space.chain(files).collect()
}

#[cfg(test)]
mod tests;
