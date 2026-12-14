mod composing;
mod forwards;
mod items;
mod panels;
mod removing;
mod sessions;
mod syncing;
mod ui;

use shoal_protocol::{subscriptions::records::Topic, time::UnixTime};

use crate::{
    effects::{DaemonEffect, Effect},
    messages::Msg,
    replica::{Replica, ReplicaContents},
    settings::Settings,
    writes::{Write, Writes},
};
pub(crate) use composing::{start_of, takes_branch};
pub(crate) use forwards::{Forward, Forwards};
pub(crate) use sessions::Sessions;
pub(crate) use ui::{Draft, Load, Removing, Selection, Ui};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Config {
    pub stores_replica: bool,
    /// The shell draws in a theme the user sets. One that takes its
    /// colours from where it runs, as a terminal's, offers none.
    pub offers_theme: bool,
}

#[derive(Debug, Clone)]
pub struct Model {
    pub(crate) config: Config,
    pub(crate) now: UnixTime,
    pub(crate) replica: Replica,
    pub(crate) writes: Writes,
    pub(crate) settings: Settings,
    pub(crate) ui: Ui,
    pub(crate) forwards: Forwards,
    pub(crate) sessions: Sessions,
}

impl Model {
    pub fn new(
        config: Config,
        now: UnixTime,
        stored: Option<ReplicaContents>,
    ) -> (Self, Vec<Effect>) {
        let model = Self {
            config,
            now,
            replica: stored.map(Replica::from_contents).unwrap_or_default(),
            writes: Writes::default(),
            settings: Settings::default(),
            ui: Ui::default(),
            forwards: Forwards::default(),
            sessions: Sessions::default(),
        };
        let subscribe = DaemonEffect::Subscribe {
            topics: Topic::ALL.to_vec(),
        };
        (model, vec![Effect::Daemon(subscribe)])
    }

    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        let mut effects = self.apply(msg);
        effects.extend(self.follow_shown_items());
        effects.extend(self.follow_shown_session());
        effects
    }

    fn apply(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Records { source, update, at } => self.apply_records(source, update, at),
            Msg::SourceLost { source, reason } => self.lose_source(source, reason),
            Msg::Tick(now) => self.tick(now),
            Msg::WriteAccepted { id, accepted } => self.accept_write(id, accepted),
            Msg::WriteRefused { id, reason } => self.refuse_write(id, reason),
            Msg::DiffLoaded {
                space,
                load,
                result,
            } => {
                self.ui.loads.diffs.finish(space, load, result);
                Vec::new()
            }
            Msg::FilesLoaded {
                space,
                load,
                result,
            } => {
                self.ui.loads.files.finish(space, load, result);
                Vec::new()
            }
            Msg::DemosLoaded {
                space,
                load,
                result,
            } => {
                self.ui.loads.demos.finish(space.clone(), load, result);
                self.stop_gone_forwards(&space)
            }
            Msg::DemoForwarded {
                space,
                name,
                result,
            } => self.demo_forwarded(space, name, result),
            Msg::SessionFollowed { space, session } => {
                self.session_followed(&space, *session);
                Vec::new()
            }
            Msg::SessionEvents { space, events } => {
                self.session_events(&space, events);
                Vec::new()
            }
            Msg::ReadEarlierSession(space) => self.read_earlier_session(space),
            Msg::SessionPageRead {
                space,
                file,
                result,
            } => {
                self.session_page_read(&space, &file, result);
                Vec::new()
            }
            Msg::SessionLost { space, reason } => {
                self.session_lost(&space, reason);
                Vec::new()
            }
            Msg::SettingsLoaded(settings) => self.load_settings(settings),
            Msg::SelectSpace(space) => self.select_space(space),
            Msg::ToggleProject(project) => {
                self.ui.toggle_project(project);
                Vec::new()
            }
            Msg::FilterSidebar(filter) => {
                self.ui.filter_sidebar(filter);
                Vec::new()
            }
            Msg::NewThread(repository) => self.draft_thread(repository),
            Msg::NewThreadOn { repository, item } => self.draft_thread_on(repository, item),
            Msg::DetachItem => self.detach_item(),
            Msg::StartChoicesRead { of, choices } => {
                self.ui.loads.starts.finish(of, Some(choices));
                Vec::new()
            }
            Msg::StartChoicesLost { of } => {
                self.ui.loads.starts.finish(of, None);
                Vec::new()
            }
            Msg::ChooseMode(mode) => {
                self.ui.choose_mode(mode);
                Vec::new()
            }
            Msg::ChooseAgent(agent) => {
                self.ui.choose_agent(agent);
                Vec::new()
            }
            Msg::ShowItems(repository) => {
                self.ui.selection = Selection::Items(repository);
                Vec::new()
            }
            Msg::EditBranch(branch) => {
                self.ui.edit_branch(branch);
                Vec::new()
            }
            Msg::EditComposer(text) => {
                self.ui.edit_composer(text);
                Vec::new()
            }
            Msg::SubmitComposer => self.submit_composer(),
            Msg::EditAnswer { thread, text } => {
                self.ui.edit_answer(thread, text);
                Vec::new()
            }
            Msg::SubmitAnswer(thread) => self.submit_answer(thread),
            Msg::Pick(pick) => self.pick(pick),
            Msg::Decide { request, approve } => self.decide(request, approve),
            Msg::ReadAlerts(alerts) => self.read_alerts(alerts),
            Msg::Interrupt(space) => {
                let interrupt = Write::Interrupt {
                    space: space.clone(),
                };
                self.control_agent(&space, interrupt)
            }
            Msg::Resume(space) => {
                let resume = Write::Resume {
                    space: space.clone(),
                };
                self.control_agent(&space, resume)
            }
            Msg::RemoveSpace(space) => self.check_removal(space),
            Msg::RemovalChecked { space, result } => {
                self.removal_checked(&space, result);
                Vec::new()
            }
            Msg::ConfirmRemoval => self.confirm_removal(),
            Msg::CancelRemoval => {
                self.ui.removal = None;
                Vec::new()
            }
            Msg::Rename { space, name } => self.rename(space, name),
            Msg::OpenPanel(tab) => self.open_panel(tab),
            Msg::ClosePanel => {
                self.ui.close_panel();
                Vec::new()
            }
            Msg::ReloadPanel => self.load_panel(),
            Msg::ToggleDrawer => self.toggle_drawer(),
            Msg::OpenTerminal(target) => self.open_terminal(target),
            Msg::OpenPalette => {
                self.ui.open_palette();
                Vec::new()
            }
            Msg::FilterPalette(query) => {
                self.ui.filter_palette(query);
                Vec::new()
            }
            Msg::MovePalette(by) => self.move_palette(by),
            Msg::RunPalette => self.run_palette(),
            Msg::ClosePalette => {
                self.ui.close_palette();
                Vec::new()
            }
            Msg::OpenSettings => {
                self.ui.open_settings();
                Vec::new()
            }
            Msg::CloseSettings => {
                self.ui.close_settings();
                Vec::new()
            }
            Msg::ChangeSetting(change) => self.change_setting(change),
            Msg::OpenUrl(url) => self.open_url(url),
            Msg::OpenDemo { space, name } => self.open_forwarded(space, name),
            Msg::DismissNotice(id) => {
                self.ui.dismiss_notice(id);
                Vec::new()
            }
        }
    }

    fn tick(&mut self, now: UnixTime) -> Vec<Effect> {
        self.now = now;
        Vec::new()
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn replica(&self) -> &Replica {
        &self.replica
    }

    pub fn writes(&self) -> &Writes {
        &self.writes
    }
}

#[cfg(test)]
mod tests;
