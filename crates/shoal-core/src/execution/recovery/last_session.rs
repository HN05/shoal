use super::{Ending, LastSession};

pub trait LastSessionExt: Sized {
    fn moved(self) -> Self;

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
