use tokio::sync::watch;

use crate::Hub;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Causes {
    pub going: bool,
    pub walked_away: bool,
    pub low_battery: bool,
}

impl Causes {
    /// Only an announced sleep or shutdown puts an `always_on` machine at
    /// risk: a headless one reads as idle nearly all the time.
    pub(crate) fn at_risk(self, intermittent: bool) -> bool {
        self.going || (intermittent && (self.walked_away || self.low_battery))
    }
}

#[derive(Default)]
pub(crate) struct Risk {
    causes: watch::Sender<Causes>,
}

impl Risk {
    pub(crate) fn watch(&self) -> watch::Receiver<Causes> {
        self.causes.subscribe()
    }

    pub(crate) fn causes(&self) -> Causes {
        *self.causes.borrow()
    }

    pub(crate) fn set(&self, change: impl FnOnce(&mut Causes)) {
        self.causes.send_if_modified(|causes| {
            let before = *causes;
            change(causes);
            *causes != before
        });
    }
}

impl Hub {
    pub fn reads_walking_away(&self) -> bool {
        self.intermittent()
    }

    fn intermittent(&self) -> bool {
        (self.member)
            .has_availability(shoal_protocol::hub::availability::Availability::Intermittent)
    }

    pub fn walked_away(&self, away: bool) {
        self.change_risk(|causes| causes.walked_away = away);
    }

    pub(crate) fn at_risk(&self) -> bool {
        self.risk.causes().at_risk(self.intermittent())
    }

    pub(crate) fn going_dark(&self) -> bool {
        self.risk.causes().going
    }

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
