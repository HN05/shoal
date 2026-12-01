//! Whether this machine is at risk: it may soon go dark, so it keeps the
//! hub's packages of its spaces current and takes no placed lasting work.
//! `docs/design/hub.md` says what puts a machine at risk.
use tokio::sync::watch;

use crate::Hub;

/// What may soon take this machine dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Causes {
    /// It announced a sleep or a shutdown that has not ended.
    pub going: bool,
    /// Its user walked away, by the lid or idle readings.
    pub walked_away: bool,
    /// It runs on its battery, nearly empty.
    pub low_battery: bool,
}

impl Causes {
    /// Whether they put a machine at risk, which is `intermittent` or not.
    /// Only an announced sleep or shutdown puts an `always_on` machine at
    /// risk: a headless one reads as idle nearly all the time.
    pub(crate) fn at_risk(self, intermittent: bool) -> bool {
        self.going || (intermittent && (self.walked_away || self.low_battery))
    }
}

/// What this machine knows of what may take it dark.
#[derive(Default)]
pub(crate) struct Risk {
    causes: watch::Sender<Causes>,
}

impl Risk {
    /// Changes as a cause starts or ends.
    pub(crate) fn watch(&self) -> watch::Receiver<Causes> {
        self.causes.subscribe()
    }

    /// The causes now.
    pub(crate) fn causes(&self) -> Causes {
        *self.causes.borrow()
    }

    /// Apply `change`, telling receivers only when a cause changed.
    pub(crate) fn set(&self, change: impl FnOnce(&mut Causes)) {
        self.causes.send_if_modified(|causes| {
            let before = *causes;
            change(causes);
            *causes != before
        });
    }
}

impl Hub {
    /// Whether this machine reads whether its user walked away, which puts
    /// it at risk only while it is `intermittent`.
    pub fn reads_walking_away(&self) -> bool {
        self.intermittent()
    }

    fn intermittent(&self) -> bool {
        (self.member)
            .has_availability(shoal_protocol::hub::availability::Availability::Intermittent)
    }

    /// The user walked away from this machine, or is back, as the daemon
    /// reads at each reading.
    pub fn walked_away(&self, away: bool) {
        self.change_risk(|causes| causes.walked_away = away);
    }

    /// Whether this machine is at risk now.
    pub(crate) fn at_risk(&self) -> bool {
        self.risk.causes().at_risk(self.intermittent())
    }

    /// Whether this machine announces, or announced, that it goes dark.
    pub(crate) fn going_dark(&self) -> bool {
        self.risk.causes().going
    }

    /// Apply `change` to what may take this machine dark, and report its
    /// capacity again at once when that changed whether it is at risk.
    pub(crate) fn change_risk(&self, change: impl FnOnce(&mut Causes)) {
        let before = self.at_risk();
        self.risk.set(change);
        if self.at_risk() != before {
            self.capacity_changed();
        }
    }
}

#[cfg(test)]
mod tests;
