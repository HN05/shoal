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
    starts::{StartItem, TitledItem},
    time::ago_phrase,
};

#[derive(Debug, Clone)]
pub struct ItemsView {
    pub repository: String,
    pub read: String,
    pub error: Option<String>,
    pub stale: Option<String>,
    pub issues: Vec<ItemRow>,
    pub prs: Vec<ItemRow>,
    pub new_thread: Action,
}

#[derive(Debug, Clone)]
pub struct ItemRow {
    pub number: String,
    pub title: String,
    pub labels: Vec<String>,
    pub draft: bool,
    pub shoal: Vec<String>,
    pub actions: Vec<Action>,
    /// What drafts a thread that starts on the item, while no thread
    /// works it and no start of one waits.
    pub start: Option<Action>,
}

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
        start: unworked(open).then(|| start(open)),
    }
}

/// Whether no space works the item and no start on it waits in the queue,
/// so the daemon takes a start on it.
fn unworked(open: &OpenItem) -> bool {
    let worked = (open.spaces.iter()).any(|linking| linking.relation == Relation::Assigned);
    !worked && open.queued.is_empty()
}

fn start(open: &OpenItem) -> Action {
    let item = match open.item.kind {
        ItemKind::Issue => StartItem::Issue(open.item.number),
        ItemKind::Pr => StartItem::Pr(open.item.number),
    };
    Action::new(
        "Start a thread",
        Msg::NewThreadOn {
            repository: open.repository_id.clone(),
            item: TitledItem {
                item,
                title: open.item.title.clone(),
            },
        },
    )
}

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

fn hold_text(held: &HeldBy) -> String {
    match held {
        HeldBy::Memory { .. } | HeldBy::Booked { .. } => "held for memory".to_owned(),
        HeldBy::ItemsClaimed | HeldBy::NoWaitingWrapper | HeldBy::DiskRecovery => {
            format!(
                "held by {}",
                shoal_protocol::queue::holds::held_by_label(held)
            )
        }
        HeldBy::Disk => "held for disk space".to_owned(),
        HeldBy::MaxHeavyAgents | HeldBy::RepositoryLimit => {
            "held by the limit on running agents".to_owned()
        }
        HeldBy::MaxJobs
        | HeldBy::Permits
        | HeldBy::Unestimated
        | HeldBy::BehindUnestimated
        | HeldBy::BehindBooking { .. } => "held behind other work".to_owned(),
        HeldBy::Reading { .. } | HeldBy::Pressure | HeldBy::Cpu { .. } | HeldBy::Recovery => {
            "held for the machine's load".to_owned()
        }
        HeldBy::Moving => "held while its space moves".to_owned(),
        HeldBy::Hub => "held until the hub is in reach".to_owned(),
        HeldBy::RestoringPlace => "held while its terminal restores its place".to_owned(),
        HeldBy::Warming { .. } => "held for the warming of its caches".to_owned(),
        HeldBy::CachesBusy { .. } => "held for a cache others use".to_owned(),
        HeldBy::OomBackoff { .. } => "held after repeated OOM kills".to_owned(),
        HeldBy::UpstreamLimit { .. } => "held by its agent's rate limit".to_owned(),
    }
}

#[cfg(test)]
mod tests;
