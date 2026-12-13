use std::{ffi::OsString, time::Duration};

use anyhow::{Context as _, Result};
use crossterm::event::{Event, EventStream};
use futures_util::StreamExt as _;
use quay_core::{
    Config,
    effects::{ShellEffect, TerminalTarget},
    views::Main,
};
use quay_native::App;
use shoal_client::connection::Connector;
use tokio::time::{Interval, MissedTickBehavior};

use crate::{
    input::{self, Outcome},
    platform,
    shell::Shell,
    terminal, ui,
};

/// How long a frame of an animation shows.
const FRAME: Duration = Duration::from_millis(100);

/// Run the client on the user's terminal against `connector`'s daemon,
/// which looks for agents on `search_path`, until the user quits.
pub async fn run(connector: Connector, search_path: OsString) -> Result<()> {
    let (app, effects) = App::start(connector, Config::default(), search_path);
    let screen = terminal::Screen::enter().context("Could not take over the terminal")?;
    let shell = Shell {
        palette: ui::Palette::over(screen.background),
        ..Shell::default()
    };
    let mut client = Client {
        app,
        screen,
        shell,
        events: EventStream::new(),
    };
    client.run_effects(effects);
    let mut frames = frames();
    loop {
        client.draw()?;
        tokio::select! {
            event = client.events.next() => {
                let event = event.context("The terminal closed")??;
                match client.on_event(event) {
                    Step::Continue => {}
                    Step::Quit => return Ok(()),
                }
            }
            effects = client.app.next() => client.run_effects(effects),
            _ = frames.tick(), if client.shell.animated => client.shell.tick.0 += 1,
        }
    }
}

/// The ticks that move the mark of work under way. The loop reads none
/// while nothing moves, and the ticks it then missed are skipped.
fn frames() -> Interval {
    let mut frames = tokio::time::interval(FRAME);
    frames.set_missed_tick_behavior(MissedTickBehavior::Skip);
    frames
}

enum Step {
    Continue,
    Quit,
}

/// The client while it runs: the core's model, the terminal it draws on,
/// and what it reads from that terminal.
struct Client {
    app: App,
    screen: terminal::Screen,
    shell: Shell,
    events: EventStream,
}

impl Client {
    fn draw(&mut self) -> Result<()> {
        let shown = self.app.model().screen();
        self.shell.follow(shown_thread(&shown.main));
        self.shell.follow_panel(shown_panel_tab(&shown));
        let mut drawn = ui::Drawn::default();
        (self.screen.terminal).draw(|frame| drawn = ui::draw(frame, &shown, &self.shell))?;
        self.shell.fit(drawn);
        Ok(())
    }

    fn on_event(&mut self, event: Event) -> Step {
        let shown = self.app.model().screen();
        match input::handle(&mut self.shell, &shown, event) {
            Outcome::Quit => Step::Quit,
            Outcome::Copy(text) => {
                if let Err(error) = self.screen.copy(&text) {
                    self.shell.failure = Some(format!("{error:#}"));
                }
                Step::Continue
            }
            Outcome::Send(msgs) => {
                for msg in msgs {
                    let effects = self.app.send(msg);
                    self.run_effects(effects);
                }
                Step::Continue
            }
        }
    }

    /// Run `effects`, and show the user why one failed.
    fn run_effects(&mut self, effects: Vec<ShellEffect>) {
        for effect in effects {
            if let Err(error) = self.run_effect(effect) {
                self.shell.failure = Some(format!("{error:#}"));
            }
        }
    }

    fn run_effect(&mut self, effect: ShellEffect) -> Result<()> {
        match effect {
            ShellEffect::OpenUrl(url) => platform::open(&url),
            ShellEffect::OpenTerminal(target) => self.show_terminal(&target),
            // The terminal client has no stored settings and no replica of
            // its own yet.
            ShellEffect::SaveSettings(_) | ShellEffect::Store(_) => Ok(()),
        }
    }

    /// Lend the terminal to `target` until the user leaves it. The client
    /// has no drawer to keep it in, so the core's closes again.
    fn show_terminal(&mut self, target: &TerminalTarget) -> Result<()> {
        // A stream that waits for input reads what the user types to the
        // terminal shown, so a new one replaces it before that runs.
        drop(std::mem::replace(&mut self.events, EventStream::new()));
        let shown = self.screen.lend(|| platform::show(target));
        self.close_drawer();
        shown?
    }

    fn close_drawer(&mut self) {
        if let Some(drawer) = self.app.model().screen().drawer {
            let effects = self.app.send(drawer.close.msg);
            self.run_effects(effects);
        }
    }
}

/// The label of the panel's tab that `screen` shows.
fn shown_panel_tab(screen: &quay_core::views::Screen) -> Option<&'static str> {
    let (_, panel) = crate::panel::shown(screen)?;
    (panel.tabs.iter()).find_map(|tab| tab.selected.then_some(tab.label))
}

/// What tells the thread `main` shows apart from another.
fn shown_thread(main: &Main) -> Option<String> {
    match main {
        Main::Thread(view) => Some(view.space.to_string()),
        Main::Draft(view) => Some(format!("draft:{}", view.project)),
        Main::Items(view) => Some(format!("items:{}", view.repository)),
        Main::Empty => None,
    }
}

#[cfg(test)]
mod tests;
