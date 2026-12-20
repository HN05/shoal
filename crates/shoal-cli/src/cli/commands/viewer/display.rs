use std::path::Path;

use anyhow::{Result, bail};
use shoal_protocol::attaching::ToSession;

use super::{Resume, resume_point, terminal};
use crate::{
    cli::args::sessions::View,
    client::following::{Ended, Event, Followed},
    env::Environment,
};

mod clipboard;

use clipboard::Clipboard;

const CTRL_C: u8 = 0x03;

pub(super) struct Shown {
    machine: String,
    link: Link,
    resume: Resume,
    clipboard: Clipboard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Attaching,
    Attached,
    Down,
}

impl Shown {
    pub(super) fn new(state: &Path, followed: &Followed, machine: &str) -> Self {
        let resume = Resume {
            state: state.to_owned(),
            space: followed.space().clone(),
            machine: machine.to_owned(),
        };
        if let Some(view) = resume_point(followed) {
            resume.register(view);
        }
        Self {
            machine: machine.to_owned(),
            link: Link::Attaching,
            resume,
            clipboard: Clipboard::default(),
        }
    }

    pub(super) fn show(
        &mut self,
        event: Option<Event>,
        env: &Environment,
    ) -> Result<Option<Ended>> {
        let Some(event) = event else {
            bail!("stopped following machine {}", self.machine);
        };
        match event {
            Event::Attached => {
                terminal::prepare_for_session(env)?;
                self.link = Link::Attached;
                self.clipboard = Clipboard::default();
            }
            Event::Screen(bytes) => terminal::show_bytes(&self.clipboard.screen(bytes))?,
            Event::Chosen(session) => self.resume.chosen(session.place),
            Event::Conversation => self.resume.register(View::Conversation),
            Event::Moved { machine } => {
                self.link = Link::Attaching;
                self.resume.moved(&machine);
                self.machine = machine;
            }
            Event::Lost { running, .. } => {
                self.link = Link::Down;
                terminal::lost_notice(&self.machine, &running);
            }
            Event::Ended(ended) => return Ok(Some(ended)),
            Event::Failed(error) => return Err(error),
        }
        Ok(None)
    }

    pub(super) fn typed(&mut self, typed: Option<Vec<u8>>) -> Result<ToSession> {
        let Some(typed) = typed else {
            bail!("the terminal's input ended");
        };
        self.clipboard.input(&typed);
        let machine = &self.machine;
        match self.link {
            Link::Attaching if typed.contains(&CTRL_C) => {
                bail!("stopped attaching to machine {machine}")
            }
            Link::Down if typed.contains(&CTRL_C) => {
                bail!("stopped attaching again to machine {machine}")
            }
            _ => Ok(ToSession::Keys(typed)),
        }
    }
}

#[cfg(test)]
mod tests;
