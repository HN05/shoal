//! The panels around the thread: the right panel, the terminal drawer, the
//! command palette and settings.
use crate::{
    effects::{DaemonEffect, Effect, ShellEffect, TerminalTarget},
    messages::PanelTab,
    settings::Change,
    views::palette,
};

use super::Model;

impl Model {
    pub(super) fn open_panel(&mut self, tab: PanelTab) -> Vec<Effect> {
        self.ui.panel = Some(tab);
        self.load_panel()
    }

    /// Read what the open panel shows of the selected space.
    pub(super) fn load_panel(&mut self) -> Vec<Effect> {
        let (Some(tab), Some(space)) = (self.ui.panel, self.ui.selected_space().cloned()) else {
            return Vec::new();
        };
        let has_worktree =
            (self.replica.space(&space)).is_some_and(|record| record.space.worktree.is_some());
        let effect = match tab {
            PanelTab::Diff if has_worktree => {
                let load = self.ui.loads.next_id();
                self.ui.loads.diffs.start(space.clone(), load);
                DaemonEffect::LoadDiff { space, load }
            }
            PanelTab::Files => {
                let load = self.ui.loads.next_id();
                self.ui.loads.files.start(space.clone(), load);
                DaemonEffect::LoadFiles { space, load }
            }
            PanelTab::Preview if has_worktree => {
                let load = self.ui.loads.next_id();
                self.ui.loads.demos.start(space.clone(), load);
                DaemonEffect::LoadDemos { space, load }
            }
            PanelTab::Diff | PanelTab::Preview | PanelTab::Pr => return Vec::new(),
        };
        vec![Effect::Daemon(effect)]
    }

    /// Read what the open panel shows of the selected space once its record
    /// is known, when nothing has read it yet, as for a space a start just
    /// created.
    pub(super) fn load_unread_panel(&mut self) -> Vec<Effect> {
        let (Some(tab), Some(space)) = (self.ui.panel, self.ui.selected_space()) else {
            return Vec::new();
        };
        let loads = &self.ui.loads;
        let unread = match tab {
            PanelTab::Diff => loads.diffs.get(space).is_none(),
            PanelTab::Files => loads.files.get(space).is_none(),
            PanelTab::Preview => loads.demos.get(space).is_none(),
            PanelTab::Pr => false,
        };
        match unread && self.replica.space(space).is_some() {
            true => self.load_panel(),
            false => Vec::new(),
        }
    }

    pub(super) fn toggle_drawer(&mut self) -> Vec<Effect> {
        self.ui.drawer.open = !self.ui.drawer.open;
        self.show_drawer()
    }

    /// Show the selected space's terminals in the open drawer: the one it
    /// showed last for that space, else its agent's.
    pub(super) fn show_drawer(&mut self) -> Vec<Effect> {
        if !self.ui.drawer.open {
            return Vec::new();
        }
        let Some(space) = self.ui.selected_space().cloned() else {
            return Vec::new();
        };
        let target = (self.ui.drawer.active.clone())
            .filter(|target| *target.space() == space)
            .unwrap_or(TerminalTarget::Agent {
                space: space.clone(),
            });
        self.ui.drawer.active = Some(target.clone());
        let load = self.ui.loads.next_id();
        self.ui.loads.demos.start(space.clone(), load);
        vec![
            Effect::Daemon(DaemonEffect::LoadDemos { space, load }),
            Effect::Shell(ShellEffect::OpenTerminal(target)),
        ]
    }

    pub(super) fn open_terminal(&mut self, target: TerminalTarget) -> Vec<Effect> {
        self.ui.drawer.open = true;
        self.ui.drawer.active = Some(target.clone());
        vec![Effect::Shell(ShellEffect::OpenTerminal(target))]
    }

    pub(super) fn move_palette(&mut self, by: isize) -> Vec<Effect> {
        let count = palette::items(self).len();
        if let Some(state) = &mut self.ui.palette
            && count > 0
        {
            let last = count - 1;
            state.selected = state.selected.saturating_add_signed(by).min(last);
        }
        Vec::new()
    }

    /// Run the palette's selected item, closing the palette.
    /// Run the item the palette shows as selected, which stays in its list
    /// when the list shrinks below the selection.
    pub(super) fn run_palette(&mut self) -> Vec<Effect> {
        let item = palette::items(self).into_iter().find(|item| item.selected);
        self.ui.close_palette();
        match item {
            Some(item) => self.update(item.action.msg),
            None => Vec::new(),
        }
    }

    pub(super) fn change_setting(&mut self, change: Change) -> Vec<Effect> {
        self.settings.apply(change);
        vec![Effect::Shell(ShellEffect::SaveSettings(self.settings))]
    }

    pub(super) fn open_url(&mut self, url: String) -> Vec<Effect> {
        vec![Effect::Shell(ShellEffect::OpenUrl(url))]
    }
}
