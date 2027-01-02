use super::{Ending, LastSession};

pub trait LastSessionExt: Sized {
    fn moved(self) -> Self;

    fn ending(&self) -> Ending<'_>;

    /// It has no conversation to go on from.
    fn starts_fresh(&self) -> bool;
}

impl LastSessionExt for LastSession {
    fn starts_fresh(&self) -> bool {
        self.restart.as_ref().is_some_and(|brief| brief.fresh)
    }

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
            prompt: (self.restart.as_ref()).and_then(|brief| brief.prompt.as_deref()),
        }
    }
}
