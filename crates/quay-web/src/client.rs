//! The client's loop: the core's model, updated by what the user does and
//! by what answers its daemon effects.
use std::collections::VecDeque;

use quay_core::{
    Config, Model, Msg,
    effects::{Effect, ShellEffect},
    views::Screen,
};

use crate::sample::Sample;

pub struct Client {
    model: Model,
    sample: Sample,
}

impl Client {
    /// A client over `sample`, opened on its first space, with the shell
    /// effects its start asks for.
    pub fn start(sample: Sample) -> (Self, Vec<ShellEffect>) {
        let config = Config {
            offers_theme: true,
            ..Config::default()
        };
        let (model, effects) = Model::new(config, sample.now(), None);
        let first = sample.first_space();
        let mut client = Self { model, sample };
        let mut shell = client.run(effects);
        shell.extend(client.send(Msg::SelectSpace(first)));
        (client, shell)
    }

    pub fn screen(&self) -> Screen {
        self.model.screen()
    }

    /// Apply `msg` and every answer to the daemon effects it leads to, with
    /// the shell effects they ask for.
    pub fn send(&mut self, msg: Msg) -> Vec<ShellEffect> {
        let effects = self.model.update(msg);
        self.run(effects)
    }

    /// Run the palette item of `action`, which the user points at. The
    /// palette closes first, as it does for `Msg::RunPalette`.
    pub fn run_palette_item(&mut self, action: Msg) -> Vec<ShellEffect> {
        let mut shell = self.send(Msg::ClosePalette);
        shell.extend(self.send(action));
        shell
    }

    fn run(&mut self, effects: Vec<Effect>) -> Vec<ShellEffect> {
        let mut shell = Vec::new();
        let mut waiting: VecDeque<Effect> = effects.into();
        while let Some(effect) = waiting.pop_front() {
            match effect {
                Effect::Shell(effect) => shell.push(effect),
                Effect::Daemon(effect) => {
                    for answer in self.sample.answer(effect) {
                        waiting.extend(self.model.update(answer));
                    }
                }
            }
        }
        shell
    }
}

#[cfg(test)]
mod tests;
