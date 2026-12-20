mod keys;
mod screen;

pub(super) use keys::Key;
use keys::Keys;
use screen::{Screen, Wake};

use crate::model::Protection;

pub(in super::super) struct Place(Shown);

enum Shown {
    /// Boxed since the terminal settings `keys` restores make the variant large
    /// on macOS.
    Terminal { screen: Box<Screen>, keys: Keys },
    /// Standard error reads no keys.
    Lines,
}

impl Place {
    pub(super) fn show(protection: &Protection) -> Self {
        let Some(keys) = Keys::open() else {
            eprintln!(
                "shoal: agent stopped: {}; waiting until {}; the agent resumes automatically",
                protection.cause,
                protection.wakes()
            );
            return Self(Shown::Lines);
        };
        let mut screen = Box::new(Screen::new(protection));
        screen.open();
        Self(Shown::Terminal { screen, keys })
    }

    #[cfg(test)]
    pub(in super::super) fn lines() -> Self {
        Self(Shown::Lines)
    }

    /// Never without a terminal.
    pub(super) async fn key(&mut self) -> Key {
        match &mut self.0 {
            Shown::Terminal { keys, .. } => keys.next().await,
            Shown::Lines => std::future::pending().await,
        }
    }

    pub(super) fn note(&mut self, line: String) {
        match &mut self.0 {
            Shown::Terminal { screen, .. } => screen.note(line),
            Shown::Lines => eprintln!("shoal: {line}"),
        }
    }

    pub(super) fn waking(&mut self) {
        self.show_wake(Wake::Waking);
    }

    pub(super) fn wake_unsent(&mut self, error: &anyhow::Error) {
        self.show_wake(Wake::Unsent(format!("{error:#}")));
    }

    fn show_wake(&mut self, wake: Wake) {
        if let Shown::Terminal { screen, .. } = &mut self.0 {
            screen.wake(wake);
        }
    }
}
