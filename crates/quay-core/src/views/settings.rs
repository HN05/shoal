//! The settings screen.
use super::Action;
use crate::{
    Model, Msg,
    settings::{Change, Theme},
};

#[derive(Debug, Clone)]
pub struct SettingsView {
    pub rows: Vec<SettingRow>,
    pub close: Action,
}

#[derive(Debug, Clone)]
pub struct SettingRow {
    pub label: &'static str,
    pub description: &'static str,
    pub control: Control,
}

#[derive(Debug, Clone)]
pub enum Control {
    /// On or off; its action turns it the other way.
    Toggle { on: bool, toggle: Action },
    /// One of several options.
    Choice { options: Vec<Choice> },
}

#[derive(Debug, Clone)]
pub struct Choice {
    pub selected: bool,
    pub choose: Action,
}

pub(crate) fn settings(model: &Model) -> Option<SettingsView> {
    if !model.ui.settings_open {
        return None;
    }
    let settings = &model.settings;
    let themes = (Theme::ALL.into_iter())
        .map(|theme| Choice {
            selected: settings.theme == theme,
            choose: Action::new(theme.label(), Msg::ChangeSetting(Change::Theme(theme))),
        })
        .collect();
    let rows = vec![
        SettingRow {
            label: "Theme",
            description: "Light, dark, or as the system appears",
            control: Control::Choice { options: themes },
        },
        toggle(
            "Show done threads",
            "List threads whose work is done in the sidebar",
            settings.show_done,
            Change::ShowDone(!settings.show_done),
        ),
        toggle(
            "Show chats",
            "List chats beside workspaces in the sidebar",
            settings.show_chats,
            Change::ShowChats(!settings.show_chats),
        ),
    ];
    Some(SettingsView {
        rows,
        close: Action::new("Close", Msg::CloseSettings),
    })
}

fn toggle(label: &'static str, description: &'static str, on: bool, change: Change) -> SettingRow {
    let verb = if on { "Turn off" } else { "Turn on" };
    SettingRow {
        label,
        description,
        control: Control::Toggle {
            on,
            toggle: Action::new(verb, Msg::ChangeSetting(change)),
        },
    }
}
