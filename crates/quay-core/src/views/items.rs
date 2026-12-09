//! A repository's open issues and PRs, each with what Shoal does about it,
//! to start work from.
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    forge::items::link::ItemKind,
    model::HeldBy,
    model::Relation,
    subscriptions::records::{OpenItem, QueuedLaunch},
};

use super::{Action, Role, sidebar::title, stale_text};
use crate::{
    Model, Msg,
    replica::{Source, Stale},
    time::ago_phrase,
};

#[derive(Debug, Clone)]
pub struct ItemsView {
    /// The repository's name.
    pub repository: String,
    /// Such as `Read 5m ago`, or `Not read yet`.
    pub read: String,
    /// Why the latest read failed, such as a missing token; the items stay
    /// as the last read found them.
    pub error: Option<String>,
    /// Why the list may be out of date, while the client cannot reach its
    /// source, with why the subscription to it was lost.
    pub stale: Option<String>,
    /// The open issues, newest first.
    pub issues: Vec<ItemRow>,
    /// The open PRs, newest first.
    pub prs: Vec<ItemRow>,
    pub new_thread: Action,
}

#[derive(Debug, Clone)]
pub struct ItemRow {
    /// Such as `#12`.
    pub number: String,
    pub title: String,
    pub labels: Vec<String>,
    pub draft: bool,
    /// What Shoal does about it, such as `Worked in Fix the login` or
    /// `Queued, waiting for #3`; none while Shoal does nothing.
    pub shoal: Vec<String>,
    /// Opens it on the forge, then goes to each space that links it.
    pub actions: Vec<Action>,
}

/// The open items of `repository`, as the client last heard of them.
pub(crate) fn items(model: &Model, repository: &RepositoryId) -> ItemsView {
    let name = (model.replica.repositories())
        .find(|found| found.id == *repository)
        .map_or_else(
            || repository.to_string(),
            |found| found.display_name().to_owned(),
        );
    let read = model.replica.repository_items(repository);
    let mut items: Vec<&OpenItem> = model.replica.open_items_of(repository).collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.item.number));
    let rows = |kind: ItemKind| {
        (items.iter())
            .filter(|item| item.item.kind == kind)
            .map(|item| row(model, item))
            .collect()
    };
    ItemsView {
        repository: name,
        read: match read.and_then(|read| read.read_at) {
            Some(at) => format!("Read {}", ago_phrase(at, model.now)),
            None => "Not read yet".to_owned(),
        },
        error: read.and_then(|read| read.error.clone()),
        stale: stale(model, repository),
        issues: rows(ItemKind::Issue),
        prs: rows(ItemKind::Pr),
        new_thread: Action::with_role(
            "New thread",
            Msg::NewThread(repository.clone()),
            Role::Primary,
        ),
    }
}

/// Why `repository`'s list may be out of date: its subscription cannot be
/// reached, since when, and why it was lost.
fn stale(model: &Model, repository: &RepositoryId) -> Option<String> {
    let state = (model.replica).source_state(&Source::open_items(repository))?;
    if state.reachable {
        return None;
    }
    let since = stale_text(
        Stale {
            last_current: state.last_current,
        },
        model.now,
    );
    match model.ui.items_lost.as_ref() {
        Some(reason) => Some(format!("{since}: {reason}")),
        None => Some(since),
    }
}

fn row(model: &Model, open: &OpenItem) -> ItemRow {
    let item = &open.item;
    let space_title = |id| {
        (model.replica.space(id)).map_or_else(|| id.to_string(), |record| title(model, record))
    };
    let linked = open.spaces.iter().map(|linking| {
        let verb = match linking.relation {
            Relation::Assigned => "Worked in",
            Relation::Opened => "Opened by",
            Relation::Related => "Related to",
        };
        format!("{verb} {}", space_title(&linking.space_id))
    });
    let queued = open.queued.iter().map(queued_text);
    let blocks = (open.blocks.iter()).map(|space| format!("Blocks {}", space_title(space)));
    let goes = open.spaces.iter().map(|linking| {
        let label = format!("Go to {}", space_title(&linking.space_id));
        Action::new(label, Msg::SelectSpace(linking.space_id.clone()))
    });
    ItemRow {
        number: format!("#{}", item.number),
        title: item.title.clone(),
        labels: item.labels.clone(),
        draft: item.pr.as_ref().is_some_and(|pr| pr.draft),
        shoal: linked.chain(queued).chain(blocks).collect(),
        actions: std::iter::once(Action::new("Open", Msg::OpenUrl(item.url.url().to_owned())))
            .chain(goes)
            .collect(),
    }
}

/// A queued launch as its item's row says it, with what holds it: the
/// work it waits for, and what kept it from starting.
fn queued_text(queued: &QueuedLaunch) -> String {
    let waiting = match queued.blockers.as_slice() {
        [] => None,
        blockers => Some(format!("waiting for {}", blockers.join(", "))),
    };
    let held = queued.held_by.as_ref().map(hold_text);
    let reasons: Vec<String> = waiting.into_iter().chain(held).collect();
    match reasons.as_slice() {
        [] => "Queued".to_owned(),
        reasons => format!("Queued, {}", reasons.join(", ")),
    }
}

/// What kept a queued launch from starting, as a phrase.
fn hold_text(held: &HeldBy) -> String {
    match held {
        HeldBy::Memory { .. } | HeldBy::Booked { .. } => "held for memory".to_owned(),
        HeldBy::Disk => "held for disk space".to_owned(),
        HeldBy::MaxHeavyAgents | HeldBy::RepositoryLimit => {
            "held by the limit on running agents".to_owned()
        }
        HeldBy::MaxJobs
        | HeldBy::Permits
        | HeldBy::Unestimated
        | HeldBy::BehindUnestimated
        | HeldBy::BehindBooking { .. }
        | HeldBy::BehindBuild => "held behind other work".to_owned(),
        HeldBy::Reading | HeldBy::Cpu { .. } => "held for the machine's load".to_owned(),
        HeldBy::Moving => "held while its space moves".to_owned(),
        HeldBy::Hub => "held until the hub is in reach".to_owned(),
        HeldBy::UpstreamLimit { .. } => "held by its agent's rate limit".to_owned(),
    }
}

#[cfg(test)]
mod tests;
