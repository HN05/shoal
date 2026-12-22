use shoal_protocol::env::{Environment, TEST_IGNORE_HOST_POWER};

/// Whether the daemon acts on the machine's power: its battery, sleeps and
/// shutdowns, and whether its user walked away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPower {
    Followed,
    /// The daemon reads none of it, as though the machine stays on mains
    /// power, awake, with its user present.
    Ignored,
}

impl HostPower {
    /// How a daemon that inherited `inherited` treats the machine's power.
    /// Only a `debug` build heeds [`TEST_IGNORE_HOST_POWER`].
    pub fn inherited(inherited: &Environment, debug: bool) -> Self {
        if debug && inherited.is_set(TEST_IGNORE_HOST_POWER) {
            Self::Ignored
        } else {
            Self::Followed
        }
    }

    pub fn followed(self) -> bool {
        self == Self::Followed
    }
}

#[cfg(test)]
mod tests;
