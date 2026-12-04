//! The right panel: the selected space's diff, attached files, previews and
//! PRs.
mod diff;
mod links;

pub use diff::{DiffFile, DiffLine, DiffView, Hunk, LineKind};
pub use links::{Checks, PrCard};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    demos::{Kind, Running},
    files::AttachedFile,
};

use super::{Action, Role};
use crate::{
    Model, Msg,
    messages::PanelTab,
    model::{Forward, Load},
    time::ago,
};

#[derive(Debug, Clone)]
pub struct Panel {
    pub tabs: Vec<Tab>,
    pub content: Content,
    pub close: Action,
    /// Reads the content again, for a tab that reads it.
    pub reload: Option<Action>,
}

#[derive(Debug, Clone)]
pub struct Tab {
    pub label: &'static str,
    pub selected: bool,
    pub open: Action,
}

#[derive(Debug, Clone)]
pub enum Content {
    Diff(Loadable<DiffView>),
    Files(Loadable<Vec<FileRow>>),
    Preview(Loadable<Vec<PreviewRow>>),
    Pr(Vec<PrCard>),
    /// The tab shows nothing for this space, for the reason given.
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loadable<T> {
    Loading,
    Loaded(T),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub name: String,
    /// What the file is, when whoever attached it said.
    pub title: Option<String>,
    /// Such as `1.2 KB`.
    pub size: String,
    pub added: String,
}

#[derive(Debug, Clone)]
pub struct PreviewRow {
    pub name: String,
    pub kind: &'static str,
    /// Where it opens; for a demo on another machine, where its forward
    /// serves, since the demo's own URL names that machine's ports.
    pub url: Option<String>,
    /// The other machine that runs it.
    pub machine: Option<String>,
    /// Opens the preview; none for a demo without a page here.
    pub open: Option<Action>,
    /// Why the forward of a demo on another machine failed.
    pub failure: Option<String>,
}

pub(crate) fn panel(model: &Model) -> Option<Panel> {
    let tab = model.ui.panel?;
    let tabs = (PanelTab::ALL.into_iter())
        .map(|candidate| Tab {
            label: candidate.label(),
            selected: candidate == tab,
            open: Action::new(candidate.label(), Msg::OpenPanel(candidate)),
        })
        .collect();
    let reload = (tab != PanelTab::Pr).then(|| Action::new("Reload", Msg::ReloadPanel));
    Some(Panel {
        tabs,
        content: content(model, tab),
        close: Action::new("Close", Msg::ClosePanel),
        reload,
    })
}

fn content(model: &Model, tab: PanelTab) -> Content {
    let Some(space) = model.ui.selected_space() else {
        return Content::Unavailable("Select a thread".to_owned());
    };
    let has_worktree =
        (model.replica.space(space)).is_some_and(|record| record.space.worktree().is_some());
    let loads = &model.ui.loads;
    match tab {
        PanelTab::Diff | PanelTab::Preview if !has_worktree => {
            Content::Unavailable("The space has no worktree".to_owned())
        }
        PanelTab::Diff => Content::Diff(loadable(loads.diffs.get(space), |text| diff::parse(text))),
        PanelTab::Files => Content::Files(loadable(loads.files.get(space), |files| {
            files.iter().map(|file| file_row(model, file)).collect()
        })),
        PanelTab::Preview => Content::Preview(loadable(loads.demos.get(space), |demos| {
            (demos.iter())
                .filter_map(|demo| preview_row(demo, model.forwards.get(space, &demo.launch.name)))
                .collect()
        })),
        PanelTab::Pr => Content::Pr(links::prs(model, space)),
    }
}

/// What `load` shows once `show` turns what it read into rows; a panel
/// that has not started reading shows as loading.
fn loadable<T, V>(load: Option<&Load<T>>, show: impl FnOnce(&T) -> V) -> Loadable<V> {
    match load {
        None | Some(Load::Loading) => Loadable::Loading,
        Some(Load::Loaded(value)) => Loadable::Loaded(show(value)),
        Some(Load::Failed(reason)) => Loadable::Failed(reason.clone()),
    }
}

fn file_row(model: &Model, file: &AttachedFile) -> FileRow {
    FileRow {
        name: file.name.clone(),
        title: file.title.clone(),
        size: size(file.bytes),
        added: ago(file.created_at, model.now),
    }
}

/// `bytes` in the largest unit that keeps a whole number before the point.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// The preview of a running demo, unless it is a terminal, which the
/// terminal drawer shows. A demo on another machine opens through
/// `forward`, its forward here.
fn preview_row(demo: &Running, forward: Option<&Forward>) -> Option<PreviewRow> {
    let kind = match demo.kind {
        Kind::Terminal => return None,
        Kind::Server => "Server",
        Kind::Web => "Web page",
        Kind::Simulator => "Simulator",
    };
    let (url, open) = match &demo.machine {
        None => {
            let open = (demo.url.clone()).map(|url| primary("Open", Msg::OpenUrl(url)));
            (demo.url.clone(), open)
        }
        Some(_) => (forwarded(forward), forward_action(demo)),
    };
    let failure = match forward {
        Some(Forward::Failed(reason)) => Some(reason.clone()),
        _ => None,
    };
    Some(PreviewRow {
        name: demo.launch.name.clone(),
        kind,
        url,
        machine: demo.machine.as_ref().map(|machine| machine.name.clone()),
        open,
        failure,
    })
}

fn forwarded(forward: Option<&Forward>) -> Option<String> {
    match forward? {
        Forward::Running { location } => Some(location.clone()),
        Forward::Starting { .. } | Forward::Failed(_) => None,
    }
}

/// What forwards a demo on another machine: opening a web demo, or a
/// simulator demo's viewer while it has one, or forwarding a server
/// demo to an address here.
fn forward_action(demo: &Running) -> Option<Action> {
    let label = match demo.kind {
        Kind::Simulator if demo.viewer.is_none() => return None,
        Kind::Server => "Forward",
        Kind::Web | Kind::Simulator | Kind::Terminal => "Open",
    };
    let msg = Msg::OpenDemo {
        space: demo.workspace_id.clone(),
        name: demo.launch.name.clone(),
    };
    Some(primary(label, msg))
}

fn primary(label: &str, msg: Msg) -> Action {
    Action::with_role(label, msg, Role::Primary)
}

/// The terminal demos of `space`, for the terminal drawer.
pub(crate) fn terminal_demos<'a>(model: &'a Model, space: &SpaceId) -> Vec<&'a Running> {
    match model.ui.loads.demos.get(space) {
        Some(Load::Loaded(demos)) => (demos.iter())
            .filter(|demo| demo.kind == Kind::Terminal)
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
