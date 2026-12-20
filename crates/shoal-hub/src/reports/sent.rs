//! The summaries a machine last sent the hub, with which others a change
//! to one reaches, so a report derives only the summaries a change affects.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::hub::directory::{Report, SpaceSummary};

use super::summaries::Derived;

#[derive(Default)]
pub(super) struct Sent {
    summaries: HashMap<SpaceId, Kept>,
    ids: Arc<HashSet<SpaceId>>,
    children: Dependents,
    naming: Dependents,
    stacked: Dependents,
    repositories: HashMap<RepositoryId, BTreeSet<SpaceId>>,
}

struct Kept {
    summary: SpaceSummary,
    json: String,
    repository: Option<RepositoryId>,
    names: BTreeSet<SpaceId>,
}

/// The spaces whose summaries read each space's.
#[derive(Default)]
struct Dependents(HashMap<SpaceId, BTreeSet<SpaceId>>);

impl Dependents {
    fn add(&mut self, of: &SpaceId, dependent: &SpaceId) {
        self.0
            .entry(of.clone())
            .or_default()
            .insert(dependent.clone());
    }

    fn remove(&mut self, of: &SpaceId, dependent: &SpaceId) {
        if let Some(dependents) = self.0.get_mut(of) {
            dependents.remove(dependent);
            if dependents.is_empty() {
                self.0.remove(of);
            }
        }
    }

    fn of(&self, id: &SpaceId) -> impl Iterator<Item = &SpaceId> {
        self.0.get(id).into_iter().flatten()
    }
}

/// What a derivation changed of the sent summaries, and the spaces whose
/// summaries read what changed, which derive next.
#[derive(Debug, Default)]
pub(super) struct Applied {
    pub changed: Vec<SpaceSummary>,
    pub removed: Vec<SpaceId>,
    pub relatives: BTreeSet<SpaceId>,
}

impl Applied {
    pub fn report(self) -> Option<Report> {
        let Self {
            changed, removed, ..
        } = self;
        (!changed.is_empty() || !removed.is_empty()).then_some(Report::Changes { changed, removed })
    }

    pub fn extend(&mut self, other: Self) {
        self.changed.extend(other.changed);
        self.removed.extend(other.removed);
        self.relatives.extend(other.relatives);
    }
}

impl Sent {
    pub fn whole(&self) -> Report {
        let summaries = self.summaries.values();
        Report::Whole(summaries.map(|kept| kept.summary.clone()).collect())
    }

    /// The IDs of the spaces it holds, shared until they change.
    pub fn ids(&self) -> Arc<HashSet<SpaceId>> {
        self.ids.clone()
    }

    /// The spaces of the repository `id`.
    pub fn of_repository(&self, id: &RepositoryId) -> impl Iterator<Item = &SpaceId> {
        self.repositories.get(id).into_iter().flatten()
    }

    /// Take `derived`, the summaries of the spaces `among` names that still
    /// exist, in place of those held for them.
    pub fn apply(&mut self, among: &BTreeSet<SpaceId>, derived: Vec<Derived>) -> Result<Applied> {
        let mut applied = Applied::default();
        let mut found = BTreeSet::new();
        for derived in derived {
            found.insert(derived.summary.id.clone());
            self.put(derived, &mut applied)?;
        }
        for id in among.difference(&found) {
            if self.remove(id).is_some() {
                applied.relatives.extend(self.subtree(id));
                applied.relatives.extend(self.naming.of(id).cloned());
                applied.relatives.extend(self.stacked.of(id).cloned());
                applied.removed.push(id.clone());
            }
        }
        applied.relatives.retain(|id| !among.contains(id));
        Ok(applied)
    }

    /// Take `derived`, the summaries of every space, in place of all held.
    pub fn replace(&mut self, derived: Vec<Derived>) -> Result<Applied> {
        let mut among: BTreeSet<SpaceId> = self.summaries.keys().cloned().collect();
        among.extend(derived.iter().map(|derived| derived.summary.id.clone()));
        let mut applied = self.apply(&among, derived)?;
        applied.relatives.clear();
        Ok(applied)
    }

    fn put(&mut self, derived: Derived, applied: &mut Applied) -> Result<()> {
        let Derived {
            summary,
            repository,
        } = derived;
        let json = serde_json::to_string(&summary)?;
        let id = summary.id.clone();
        if let Some(before) = self.summaries.get(&id)
            && before.json == json
        {
            return Ok(());
        }
        let kept = Kept {
            names: named_spaces(&serde_json::from_str(&json)?, &id),
            summary,
            json,
            repository,
        };
        let before = self.unindex(&id);
        let now = &kept.summary;
        if before
            .as_ref()
            .is_none_or(|before| read_below(&before.summary) != read_below(now))
        {
            applied.relatives.extend(self.subtree(&id));
        }
        if before
            .as_ref()
            .is_none_or(|before| before.summary.name != now.name)
        {
            applied.relatives.extend(self.naming.of(&id).cloned());
        }
        if before
            .as_ref()
            .is_none_or(|before| before.summary.unfinished != now.unfinished)
        {
            applied.relatives.extend(self.stacked.of(&id).cloned());
        }
        applied.changed.push(now.clone());
        self.insert(id, kept);
        Ok(())
    }

    fn insert(&mut self, id: SpaceId, kept: Kept) {
        self.children.add(&kept.summary.parent, &id);
        for named in &kept.names {
            self.naming.add(named, &id);
        }
        for base in stack(&kept.summary) {
            self.stacked.add(base, &id);
        }
        if let Some(repository) = &kept.repository {
            let spaces = self.repositories.entry(repository.clone()).or_default();
            spaces.insert(id.clone());
        }
        if !self.ids.contains(&id) {
            Arc::make_mut(&mut self.ids).insert(id.clone());
        }
        self.summaries.insert(id, kept);
    }

    fn remove(&mut self, id: &SpaceId) -> Option<Kept> {
        let kept = self.unindex(id)?;
        Arc::make_mut(&mut self.ids).remove(id);
        Some(kept)
    }

    /// Take the summary of the space `id` out of the indexes, keeping its ID.
    fn unindex(&mut self, id: &SpaceId) -> Option<Kept> {
        let kept = self.summaries.remove(id)?;
        self.children.remove(&kept.summary.parent, id);
        for named in &kept.names {
            self.naming.remove(named, id);
        }
        for base in stack(&kept.summary) {
            self.stacked.remove(base, id);
        }
        if let Some(repository) = &kept.repository
            && let Some(spaces) = self.repositories.get_mut(repository)
        {
            spaces.remove(id);
            if spaces.is_empty() {
                self.repositories.remove(repository);
            }
        }
        Some(kept)
    }

    /// The spaces below the space `id`, which this machine holds.
    fn subtree(&self, id: &SpaceId) -> BTreeSet<SpaceId> {
        let mut below = BTreeSet::new();
        let mut next: Vec<&SpaceId> = self.children.of(id).collect();
        while let Some(child) = next.pop() {
            if below.insert(child.clone()) {
                next.extend(self.children.of(child));
            }
        }
        below
    }
}

/// What the summaries of the spaces below a space read of it: its
/// permissions and modes narrow theirs, its agent's turn decides whether
/// their coordinator works, and their states show its name and state.
fn read_below(summary: &SpaceSummary) -> impl PartialEq + use<'_> {
    (
        (
            &summary.parent,
            &summary.name,
            &summary.mode,
            &summary.space_state,
        ),
        (summary.status, summary.agent, summary.own_agent),
        (&summary.permissions, &summary.chat_modes),
    )
}

fn stack(summary: &SpaceSummary) -> impl Iterator<Item = &SpaceId> {
    (summary.unfinished.iter()).flat_map(|unfinished| &unfinished.stack)
}

/// Every other space a summary's JSON names: each object's `id` beside a
/// `name`, as a space's reference holds them, and each `space_id`.
fn named_spaces(value: &serde_json::Value, own: &SpaceId) -> BTreeSet<SpaceId> {
    let mut names = BTreeSet::new();
    collect_names(value, &mut names);
    names.remove(own);
    names
}

fn collect_names(value: &serde_json::Value, names: &mut BTreeSet<SpaceId>) {
    match value {
        serde_json::Value::Object(fields) => {
            if let (Some(serde_json::Value::String(id)), true) =
                (fields.get("id"), fields.contains_key("name"))
            {
                names.insert(SpaceId::from(id.clone()));
            }
            if let Some(serde_json::Value::String(id)) = fields.get("space_id") {
                names.insert(SpaceId::from(id.clone()));
            }
            fields
                .values()
                .for_each(|field| collect_names(field, names));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect_names(item, names)),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
