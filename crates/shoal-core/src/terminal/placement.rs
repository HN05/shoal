use crate::config::{Effective, modes::ModeName};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Focus,
    Background,
}

impl Placement {
    pub fn of(
        settings: &Effective,
        mode: &ModeName,
        requested: Option<Self>,
        waits_for_user: bool,
    ) -> Self {
        requested.unwrap_or_else(|| Self::choose(settings.focus(mode), waits_for_user))
    }

    fn choose(setting: Option<bool>, waits_for_user: bool) -> Self {
        if setting.unwrap_or(waits_for_user) {
            Self::Focus
        } else {
            Self::Background
        }
    }
}

#[cfg(test)]
mod tests;
