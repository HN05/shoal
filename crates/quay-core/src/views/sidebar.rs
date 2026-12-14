use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    forge::{items::link::LinkKind, updates::SnapshotState},
    subscriptions::records::{RecordKey, RecordKind, SpaceRecord},
};

use super::{
    Action, Role, removal, stale_text,
    status::{Status, last_activity, status},
};
use crate::{
    Model, Msg,
    messages::ProjectKey,
    model::Selection,
    time::ago,
    writes::{Pending, Start},
};

#[derive(Debug, Clone)]
pub struct Sidebar {
    pub filter: String,
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone)]
pub struct Project {
    pub key: ProjectKey,
    pub name: String,
    pub expanded: bool,
    pub threads: Vec<ThreadRow>,
    pub toggle: Action,
    pub new_thread: Option<Action>,
    pub items: Option<Action>,
}

#[derive(Debug, Clone)]
pub struct ThreadRow {
    pub space: Option<SpaceId>,
    pub number: Option<String>,
    pub title: String,
    pub depth: usize,
    pub branch: Option<String>,
    pub status: Status,
    pub pr: Option<PrBadge>,
    pub activity: String,
    pub selected: bool,
    pub pending: bool,
    pub stale: Option<String>,
    pub open: Option<Action>,
    pub remove: Option<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrBadge {
    pub text: String,
    pub state: PrState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrState {
    Open,
    Merged,
    Closed,
    Unknown,
}

pub(crate) fn sidebar(model: &Model) -> Sidebar {
    let filter = model.ui.sidebar_filter.trim().to_lowercase();
    let mut rows = thread_rows(model, &filter);
    let mut projects = Vec::new();
    let mut repositories: Vec<_> = model.replica.repositories().collect();
    repositories.sort_by_key(|repository| std::cmp::Reverse(repository.last_used));
    let keys = repositories
        .iter()
        .map(|repository| {
            let key = ProjectKey::Repository(repository.id.clone());
            (key, repository.display_name().to_owned())
        })
        .chain([(ProjectKey::NoRepository, "No repository".to_owned())]);
    for (key, name) in keys {
        let threads = rows.remove(&key).unwrap_or_default();
        let hidden = key == ProjectKey::NoRepository || !filter.is_empty();
        if threads.is_empty() && hidden {
            continue;
        }
        projects.push(project(model, key, name, threads, filter.is_empty()));
    }
    Sidebar {
        filter: model.ui.sidebar_filter.clone(),
        projects,
    }
}

fn project(
    model: &Model,
    key: ProjectKey,
    name: String,
    threads: Vec<ThreadRow>,
    collapsible: bool,
) -> Project {
    let expanded = !collapsible || !model.ui.collapsed.contains(&key);
    let (new_thread, items) = match &key {
        ProjectKey::Repository(id) => (
            Some(Action::with_role(
                "New thread",
                Msg::NewThread(id.clone()),
                Role::Primary,
            )),
            Some(Action::new("Issues and PRs", Msg::ShowItems(id.clone()))),
        ),
        ProjectKey::NoRepository => (None, None),
    };
    Project {
        toggle: Action::new(
            if expanded { "Collapse" } else { "Expand" },
            Msg::ToggleProject(key.clone()),
        ),
        threads: if expanded { threads } else { Vec::new() },
        key,
        name,
        expanded,
        new_thread,
        items,
    }
}

fn thread_rows(model: &Model, filter: &str) -> BTreeMap<ProjectKey, Vec<ThreadRow>> {
    let shown: Vec<&SpaceRecord> = (model.replica.spaces())
        .filter(|record| listed(model, record))
        .filter(|record| filter.is_empty() || matches(model, record, filter))
        .collect();
    let mut rows: BTreeMap<ProjectKey, Vec<ThreadRow>> = BTreeMap::new();
    for (record, depth) in tree(&shown, filter.is_empty()) {
        rows.entry(project_of(record))
            .or_default()
            .push(thread_row(model, record, depth));
    }
    for (pending, start) in model.writes.starts() {
        let key = ProjectKey::Repository(start.repository.clone());
        rows.entry(key)
            .or_default()
            .insert(0, starting_row(model, pending, start));
    }
    rows
}

fn project_of(record: &SpaceRecord) -> ProjectKey {
    match record.space.repository_id() {
        Some(id) => ProjectKey::Repository(id.clone()),
        None => ProjectKey::NoRepository,
    }
}

fn listed(model: &Model, record: &SpaceRecord) -> bool {
    let space = &record.space;
    let selected = model.ui.selection == Selection::Space(space.id.clone());
    selected || model.settings.show_done || space.space_state.work.done.is_none()
}

fn matches(model: &Model, record: &SpaceRecord, filter: &str) -> bool {
    let number = record.space.number.get().to_string();
    [
        title(model, record),
        branch(record).unwrap_or_default(),
        number,
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(filter))
}

fn tree<'a>(shown: &[&'a SpaceRecord], nest: bool) -> Vec<(&'a SpaceRecord, usize)> {
    let ids: BTreeSet<&SpaceId> = shown.iter().map(|record| &record.space.id).collect();
    let parent_of = |record: &SpaceRecord| {
        (record.space.parent.as_ref())
            .map(|parent| &parent.id)
            .filter(|parent| nest && ids.contains(parent))
            .cloned()
    };
    let mut children: BTreeMap<Option<SpaceId>, Vec<&SpaceRecord>> = BTreeMap::new();
    for record in shown {
        children.entry(parent_of(record)).or_default().push(record);
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|record| std::cmp::Reverse(last_activity(record)));
    }
    let mut ordered = Vec::new();
    let mut stack: Vec<(&SpaceRecord, usize)> = (children.get(&None).into_iter().flatten())
        .rev()
        .map(|record| (*record, 0))
        .collect();
    while let Some((record, depth)) = stack.pop() {
        ordered.push((record, depth));
        let below = children.get(&Some(record.space.id.clone()));
        stack.extend(
            below
                .into_iter()
                .flatten()
                .rev()
                .map(|child| (*child, depth + 1)),
        );
    }
    ordered
}

fn thread_row(model: &Model, record: &SpaceRecord, depth: usize) -> ThreadRow {
    let space = &record.space;
    let key = RecordKey {
        kind: RecordKind::Space,
        id: space.id.to_string(),
    };
    ThreadRow {
        space: Some(space.id.clone()),
        number: Some(format!("#{}", space.number.get())),
        title: title(model, record),
        depth,
        branch: branch(record),
        status: status(record, &model.replica),
        pr: pr_badge(model, &space.id),
        activity: ago(last_activity(record), model.now),
        selected: model.ui.selection == Selection::Space(space.id.clone()),
        pending: model.writes.name_of(&space.id).is_some(),
        stale: (model.replica.stale(&key)).map(|stale| stale_text(stale, model.now)),
        open: Some(Action::new("Open", Msg::SelectSpace(space.id.clone()))),
        remove: removal::offered(model, space),
    }
}

fn starting_row(model: &Model, pending: &Pending, start: &Start) -> ThreadRow {
    let title = match (start.task.is_empty(), &start.item) {
        (true, Some(titled)) => titled.title.clone(),
        _ => first_line(&start.task),
    };
    ThreadRow {
        space: None,
        number: None,
        title,
        depth: 0,
        branch: start.branch.clone(),
        status: Status::Queued,
        pr: None,
        activity: ago(pending.issued_at, model.now),
        selected: model.ui.selection == Selection::Starting(pending.id),
        pending: true,
        stale: None,
        open: None,
        remove: None,
    }
}

pub(crate) fn title(model: &Model, record: &SpaceRecord) -> String {
    let space = &record.space;
    (model.writes.name_of(&space.id))
        .unwrap_or(&space.name)
        .to_string()
}

pub(crate) fn branch(record: &SpaceRecord) -> Option<String> {
    let worktree = record.space.worktree()?;
    worktree.head.branch().map(ToString::to_string)
}

fn pr_badge(model: &Model, space: &SpaceId) -> Option<PrBadge> {
    let mut prs: Vec<_> = (model.replica.links_of(space))
        .filter(|link| link.kind == LinkKind::Pr)
        .collect();
    prs.sort_by_key(|link| std::cmp::Reverse(link.url.number().get()));
    let newest = prs.first()?;
    let number = newest.url.number().get();
    let text = match prs.len() {
        1 => format!("#{number}"),
        count => format!("#{number} +{}", count - 1),
    };
    Some(PrBadge {
        text,
        state: pr_state(newest.state),
    })
}

pub(crate) fn pr_state(state: Option<SnapshotState>) -> PrState {
    match state {
        Some(SnapshotState::Merged) => PrState::Merged,
        Some(SnapshotState::Closed) => PrState::Closed,
        Some(SnapshotState::Open) => PrState::Open,
        _ => PrState::Unknown,
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests;
