//! The last sessions a space keeps of its agents, which a restore continues.
use super::{Ending, LastSession};

/// Operations on the client type [`LastSession`] that only the `shoal` command uses.
pub trait LastSessionExt: Sized {
    /// This session where it is not available, which starts a new one.
    fn moved(self) -> Self;

    /// How the session ended: as Shoal stopped it, or on its own, in the
    /// turn it kept.
    fn ending(&self) -> Ending<'_>;
}

impl LastSessionExt for LastSession {
    fn moved(self) -> Self {
        Self {
            session: None,
            moved: true,
            origin: None,
            ..self
        }
    }

    fn ending(&self) -> Ending<'_> {
        Ending {
            stop: self.stop.as_ref(),
            turn: self.turn,
        }
    }
}
