//! The spaces as ranking sees them: each one's priority and own tier, its
//! plan steps and when it was created, and the labels of the issues of
//! those without a priority set.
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
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};
use shoal_schedule::snapshot::{Space, Steps};

/// A space as the store records it.
struct Row {
    id: SpaceId,
    number: Option<shoal_ids::space_ids::SpaceNumber>,
    name: String,
    priority: Option<Priority>,
    /// Whether an agent has worked in it.
    started: bool,
    created_at: UnixTime,
}

/// Every space, by ID.
pub(super) fn ranked(db: &Read) -> Result<HashMap<SpaceId, Space>> {
    let mut spaces = HashMap::new();
    for mut row in rows(db)? {
        row.started |= started::agent_started(db.state(), &row.id);
        let space = space(db, &row)?;
        spaces.insert(row.id, space);
    }
    Ok(spaces)
}

fn rows(db: &Read) -> Result<Vec<Row>> {
    Ok(db
        .prepare(&format!(
            "SELECT s.id,s.number,s.record AS space_record,
                s.id NOT IN (SELECT id FROM workspaces)
                    OR EXISTS(SELECT 1 FROM space_agent_state WHERE space_id=s.id)
             FROM spaces s WHERE NOT {}",
            shoal_store::spaces::built_in("s.id")
        ))?
        .query_map([], |row| {
            let stored = shoal_store::space_records::stored(row, "space_record")?;
            let id: SpaceId = row.get(0)?;
            Ok(Row {
                priority: priority::set_on(db.state(), &id),
                id,
                number: row.get(1)?,
                name: stored.name.to_string(),
                started: row.get(3)?,
                created_at: stored.created_at,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The space `row` records, with its PRs and plan steps.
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
        awaits_worktree: awaits_worktree(db, &row.id)?,
    })
}

/// Whether the space `id` is a workspace whose preparation has yet to
/// create its worktree.
fn awaits_worktree(db: &Read, id: &SpaceId) -> Result<bool> {
    let workspace = shoal_store::spaces::find_workspace(db, id)?;
    Ok(workspace.is_some_and(|workspace| workspace.checkout.is_pending()))
}

/// The spaces without a priority set whose issues have labels, each with
/// the labels of all its issues.
pub(super) fn labelled(db: &Read) -> Result<Vec<Labelled<SpaceId>>> {
    let rows = db
        .prepare(
            "SELECT id,repository_id FROM spaces s
             WHERE repository_id IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(SpaceId, RepositoryId)>>>()?;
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

/// The priority each of the `labelled` spaces takes from its issue's
/// labels under its repository's `[priority.labels]` in `settings`, where
/// one maps; a repository without settings maps none.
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

/// Give each space of `priorities` its priority.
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

/// The PRs the space `id` opened or was assigned, each as the space last
/// saw it, or `None` before a watch or poll read it.
fn seen_prs(records: &State, id: &SpaceId) -> Result<Vec<Option<Snapshot>>> {
    let links = shoal_links::linked::space_links(records, id)?;
    let opened = (links.opened.iter()).filter(|item| item.kind() == LinkKind::Pr);
    Ok((links.prs.iter().chain(opened))
        .map(|item| shoal_links::wait::followed::seen_item(records, id, item.url.url()))
        .collect())
}

/// A space's own tier: `finishing` with a PR ready to merge among its
/// `prs`, else `started` once an agent has worked there, else `new`.
pub(super) fn tier(prs: &[Option<Snapshot>], started: bool) -> Tier {
    if prs.iter().flatten().any(ready_to_merge) {
        Tier::Finishing
    } else if started {
        Tier::Started
    } else {
        Tier::New
    }
}

/// Whether the last read of `pr` showed it open and out of draft.
fn ready_to_merge(pr: &Snapshot) -> bool {
    pr.state() == Some(SnapshotState::Open) && pr.draft() == Some(false)
}
