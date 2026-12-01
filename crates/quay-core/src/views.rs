//! The view model of each screen: what a shell shows, already sorted,
//! filtered, grouped and formatted, with the actions it offers. A shell lays
//! it out in its platform's conventions and sends each action's message
//! back.
pub mod alerts;
pub mod drawer;
pub mod items;
pub mod palette;
pub mod panel;
pub mod settings;
pub mod sidebar;
pub mod status;
pub mod thread;

use shoal_protocol::time::UnixTime;

use crate::{Model, Msg, model::Selection, replica::Stale, time::ago_phrase};

/// Something the user can do, with the message that does it.
#[derive(Debug, Clone)]
pub struct Action {
    pub label: String,
    pub msg: Msg,
    pub role: Role,
}

/// How a shell presents an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// What the screen is for, such as sending.
    Primary,
    Normal,
    /// What discards or refuses something, such as denying a request.
    Destructive,
}

impl Action {
    pub fn new(label: impl Into<String>, msg: Msg) -> Self {
        Self::with_role(label, msg, Role::Normal)
    }

    pub fn with_role(label: impl Into<String>, msg: Msg, role: Role) -> Self {
        Self {
            label: label.into(),
            msg,
            role,
        }
    }
}

/// Everything a client shows at once.
#[derive(Debug, Clone)]
pub struct Screen {
    pub sidebar: sidebar::Sidebar,
    pub main: Main,
    /// The right panel, while it is open.
    pub panel: Option<panel::Panel>,
    /// The terminal drawer, while it is open.
    pub drawer: Option<drawer::Drawer>,
    /// The command palette, while it is open.
    pub palette: Option<palette::Palette>,
    /// Settings, while they are open.
    pub settings: Option<settings::SettingsView>,
    pub notices: Vec<NoticeView>,
    /// Shoal's unread alerts to the user, such as why a push the user
    /// approved failed.
    pub alerts: Vec<alerts::AlertView>,
    /// The approval requests the user decides whose space is gone, such as
    /// issue proposals, which outlive their space; no thread shows them.
    pub requests_without_space: Vec<thread::ApprovalCard>,
}

/// What the middle of the screen shows.
#[derive(Debug, Clone)]
pub enum Main {
    /// Nothing is selected.
    Empty,
    Thread(Box<thread::ThreadView>),
    Draft(Box<thread::DraftView>),
    /// A repository's open issues and PRs.
    Items(Box<items::ItemsView>),
}

#[derive(Debug, Clone)]
pub struct NoticeView {
    pub title: String,
    pub detail: String,
    /// What the user wrote that has nowhere else to show, to copy.
    pub unsent: Option<String>,
    pub dismiss: Action,
}

impl Model {
    pub fn screen(&self) -> Screen {
        Screen {
            sidebar: sidebar::sidebar(self),
            main: main(self),
            panel: panel::panel(self),
            drawer: drawer::drawer(self),
            palette: palette::palette(self),
            settings: settings::settings(self),
            notices: notices(self),
            alerts: alerts::alerts(self),
            requests_without_space: thread::without_space(self),
        }
    }
}

fn main(model: &Model) -> Main {
    match &model.ui.selection {
        Selection::None => Main::Empty,
        Selection::Space(space) => thread::thread(model, space)
            .map(|view| Main::Thread(Box::new(view)))
            .unwrap_or(Main::Empty),
        Selection::Draft(repository) => (model.ui.drafts.get(repository))
            .map(|draft| Main::Draft(Box::new(thread::draft(model, draft))))
            .unwrap_or(Main::Empty),
        Selection::Starting(id) => thread::starting(model, *id)
            .map(|view| Main::Draft(Box::new(view)))
            .unwrap_or(Main::Empty),
        Selection::Items(repository) => Main::Items(Box::new(items::items(model, repository))),
    }
}

fn notices(model: &Model) -> Vec<NoticeView> {
    (model.ui.notices.iter())
        .map(|notice| NoticeView {
            title: notice.title.clone(),
            detail: notice.detail.clone(),
            unsent: notice.unsent.clone(),
            dismiss: Action::new("Dismiss", Msg::DismissNotice(notice.id)),
        })
        .collect()
}

/// What tells the user that a record is stale: since when it was current.
pub(crate) fn stale_text(stale: Stale, now: UnixTime) -> String {
    match stale.last_current {
        Some(at) => format!("Unreachable; last current {}", ago_phrase(at, now)),
        None => "Unreachable; never current".to_owned(),
    }
}

#[cfg(test)]
mod tests;
