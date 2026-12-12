use anyhow::{Context as _, Result};
use rustix::{
    stdio::stdin,
    termios::{OptionalActions, Termios, tcgetattr, tcsetattr},
};
use shoal_core::execution::INPUT_MODES_RESET;

use super::show_bytes;
use crate::env::Environment;

pub(super) struct RawTerminal {
    previous: Termios,
    left_by_client: bool,
}

impl RawTerminal {
    pub(super) fn enter(env: &Environment) -> Result<Self> {
        let previous = tcgetattr(stdin()).context("read the terminal's settings")?;
        let mut raw = previous.clone();
        raw.make_raw();
        tcsetattr(stdin(), OptionalActions::Now, &raw).context("enter raw mode")?;
        let terminal = Self {
            previous,
            left_by_client: false,
        };
        if !matches!(env.var("TERM"), None | Some("" | "dumb")) {
            show_bytes(INPUT_MODES_RESET.as_bytes())?;
        }
        Ok(terminal)
    }

    /// The host's client left the terminal as it found it, as when the
    /// attach there ended.
    pub(super) fn left_by_its_client(&mut self) {
        self.left_by_client = true;
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        if !self.left_by_client {
            let _ = show_bytes(INPUT_MODES_RESET.as_bytes());
        }
        let _ = tcsetattr(stdin(), OptionalActions::Now, &self.previous);
    }
}
