//! The panels around the thread.
use crate::{
    effects::{Effect, ShellEffect},
    settings::Change,
};

use super::Model;

impl Model {
    pub(super) fn change_setting(&mut self, change: Change) -> Vec<Effect> {
        self.settings.apply(change);
        vec![Effect::Shell(ShellEffect::SaveSettings(self.settings))]
    }
}
