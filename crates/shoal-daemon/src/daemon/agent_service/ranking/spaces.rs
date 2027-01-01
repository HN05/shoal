use std::collections::HashMap;

use anyhow::Result;
use shoal_daemon_base::events::started;
use shoal_store::{Read, State};

use super::{
    Settings,
    labels::{self, Labelled},
};
use crate::{
    daemon::{progress, spaces::priority},
    forge::{items::link::LinkKind, updates::SnapshotState},
};
use shoal_forge::updates::Snapshot;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};
use shoal_schedule::snapshot::{Space, Steps};

struct Row {
    id: SpaceId,
    number: Option<shoal_ids::space_ids::SpaceNumber>,
    name: String,
    priority: Option<Priority>,
    started: bool,
    created_at: UnixTime,
}

pub(super) fn ranked(db: &Read) -> Result<HashMap<SpaceId, Space>> {
    let mut spaces = HashMap::new();
    for mut row in rows(db)? {
        row.started |= started::agent_started(db.state(), &row.id)
            || shoal_store::agent_states::get(db.state(), &row.id).is_some();
        let space = space(db, &row)?;
        spaces.insert(row.id, space);
    }
    Ok(spaces)
}

fn rows(db: &Read) -> Result<Vec<Row>> {
    Ok((shoal_store::spaces::all_facts(db.state()).into_iter())
        .map(|space| Row {
            priority: priority::set_on(db.state(), &space.id),
            number: Some(space.number),
            started: !space.worktree,
            created_at: space.created_at,
            name: space.name,
            id: space.id,
        })
        .collect())
}

fn space(db: &Read, row: &Row) -> Result<Space> {
    let tier = tier(&seen_prs(db.state(), &row.id)?, row.started);
    let steps = progress::current(db.state(), &row.id).map(|progress| Steps {
        done: progress.done(),
        total: progress.steps.len(),
    });
    Ok(Space {
        label: (row.number).map_or(row.name.clone(), |number| {
            shoal_selectors::Selector::from(number).to_string()
        }),
        priority: row.priority,
        tier,
        steps: steps.unwrap_or_default(),
        created_at: row.created_at,
        awaits_seed: shoal_spaces::workspace::awaits_seeded_worktree(db.state(), &row.id)?,
    })
}

pub(super) fn labelled(db: &Read) -> Result<Vec<Labelled<SpaceId>>> {
    let rows = (shoal_store::spaces::all_facts(db.state()).into_iter())
        .filter_map(|space| Some((space.id, space.repository?)));
    let mut labelled = Vec::new();
    let unset = rows
        .into_iter()
        .filter(|(id, _)| priority::set_on(db.state(), id).is_none());
    for (id, repository) in unset {
        let labels = labels::of_issues(db.state(), &id)?;
        if !labels.is_empty() {
            labelled.push(Labelled {
                id,
                repository,
                labels,
            });
        }
    }
    Ok(labelled)
}

pub(super) fn label_priorities(
    labelled: Vec<Labelled<SpaceId>>,
    settings: &Settings,
) -> Vec<(SpaceId, Priority)> {
    let mut priorities = Vec::new();
    for space in labelled {
        let labels = space.labels.iter().map(String::as_str);
        let mapped = settings.get(&space.repository).and_then(Option::as_ref);
        if let Some(priority) = mapped.and_then(|mapped| mapped.priority.of_labels(labels)) {
            priorities.push((space.id, priority));
        }
    }
    priorities
}

pub(super) fn prioritize(
    spaces: &mut HashMap<SpaceId, Space>,
    priorities: Vec<(SpaceId, Priority)>,
) {
    for (id, priority) in priorities {
        if let Some(space) = spaces.get_mut(&id) {
            space.priority = Some(priority);
        }
    }
}

fn seen_prs(records: &State, id: &SpaceId) -> Result<Vec<Option<Snapshot>>> {
    let links = shoal_links::linked::space_links(records, id)?;
    let opened = (links.opened.iter()).filter(|item| item.kind() == LinkKind::Pr);
    Ok((links.prs.iter().chain(opened))
        .map(|item| shoal_links::wait::followed::seen_item(records, id, item.url.url()))
        .collect())
}

pub(super) fn tier(prs: &[Option<Snapshot>], started: bool) -> Tier {
    if prs.iter().flatten().any(ready_to_merge) {
        Tier::Finishing
    } else if started {
        Tier::Started
    } else {
        Tier::New
    }
}

fn ready_to_merge(pr: &Snapshot) -> bool {
    pr.state() == Some(SnapshotState::Open) && pr.draft() == Some(false)
}
