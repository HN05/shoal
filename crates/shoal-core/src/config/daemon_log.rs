//! `[machine.log]`: which events the daemon writes to its log. The
//! configuration reference describes each option.
use serde::{Deserialize, Serialize};

shoal_states::states! {
    /// The least severe events a log keeps, or none.
    LogLevel {
        Off => "off",
        Error => "error",
        Warn => "warn",
        Info => "info",
        Debug => "debug",
        Trace => "trace",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DaemonLog {
    /// Shoal's own events.
    pub level: LogLevel,
    /// The events of the libraries Shoal uses.
    pub dependencies: LogLevel,
}

impl Default for DaemonLog {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            dependencies: LogLevel::Warn,
        }
    }
}
