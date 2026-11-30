//! The user's preferences, which each shell stores the way its platform
//! does.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Whether the sidebar lists spaces whose work is done.
    pub show_done: bool,
    /// Whether the sidebar lists chats beside workspaces.
    pub show_chats: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            show_done: false,
            show_chats: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// The platform's light or dark appearance.
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// One setting the user changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Theme(Theme),
    ShowDone(bool),
    ShowChats(bool),
}

impl Settings {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Theme(theme) => self.theme = theme,
            Change::ShowDone(show) => self.show_done = show,
            Change::ShowChats(show) => self.show_chats = show,
        }
    }
}
