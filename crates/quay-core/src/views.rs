//! The view model of each screen: what a shell shows, already sorted,
//! filtered, grouped and formatted, with the actions it offers. A shell lays
//! it out in its platform's conventions and sends each action's message
//! back.
pub mod sidebar;
pub mod status;

use shoal_protocol::time::UnixTime;

use crate::{Model, Msg, replica::Stale, time::ago_phrase};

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
    pub notices: Vec<NoticeView>,
}

#[derive(Debug, Clone)]
pub struct NoticeView {
    pub title: String,
    pub detail: String,
    pub dismiss: Action,
}

impl Model {
    pub fn screen(&self) -> Screen {
        Screen {
            sidebar: sidebar::sidebar(self),
            notices: notices(self),
        }
    }
}

fn notices(model: &Model) -> Vec<NoticeView> {
    (model.ui.notices.iter())
        .map(|notice| NoticeView {
            title: notice.title.clone(),
            detail: notice.detail.clone(),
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
