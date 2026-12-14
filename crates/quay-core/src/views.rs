pub mod alerts;
pub mod drawer;
pub mod items;
pub mod palette;
pub mod panel;
pub mod removal;
pub mod settings;
pub mod sidebar;
pub mod status;
pub mod thread;

use shoal_protocol::time::UnixTime;

use crate::{Model, Msg, model::Selection, replica::Stale, time::ago_phrase};

#[derive(Debug, Clone)]
pub struct Action {
    pub label: String,
    pub msg: Msg,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Normal,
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

#[derive(Debug, Clone)]
pub struct Screen {
    pub sidebar: sidebar::Sidebar,
    pub main: Main,
    pub panel: Option<panel::Panel>,
    pub drawer: Option<drawer::Drawer>,
    pub palette: Option<palette::Palette>,
    pub settings: Option<settings::SettingsView>,
    pub removal: Option<removal::RemovalView>,
    pub notices: Vec<NoticeView>,
    pub alerts: Vec<alerts::AlertView>,
    pub read_alerts: Option<Action>,
    pub requests_without_space: Vec<thread::ApprovalCard>,
}

#[derive(Debug, Clone)]
pub enum Main {
    Empty,
    Thread(Box<thread::ThreadView>),
    Draft(Box<thread::DraftView>),
    Items(Box<items::ItemsView>),
}

#[derive(Debug, Clone)]
pub struct NoticeView {
    pub title: String,
    pub detail: String,
    pub kept: Option<Kept>,
    pub dismiss: Action,
}

/// Text a notice keeps whole for the user to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// What the user wrote and the daemon did not take.
    Unsent(String),
    /// Shell commands for the user to run again, one a line.
    Commands(String),
}

impl Kept {
    pub fn text(&self) -> &str {
        match self {
            Self::Unsent(text) | Self::Commands(text) => text,
        }
    }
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
            removal: removal::removal(self),
            notices: notices(self),
            alerts: alerts::alerts(self),
            read_alerts: alerts::read_all(self),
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
            kept: notice.kept.clone(),
            dismiss: Action::new("Dismiss", Msg::DismissNotice(notice.id)),
        })
        .collect()
}

pub(crate) fn stale_text(stale: Stale, now: UnixTime) -> String {
    match stale.last_current {
        Some(at) => format!("Unreachable; last current {}", ago_phrase(at, now)),
        None => "Unreachable; never current".to_owned(),
    }
}

#[cfg(test)]
mod tests;
