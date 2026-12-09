use serde::{Deserialize, Serialize};

shoal_states::states! {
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
    pub level: LogLevel,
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
