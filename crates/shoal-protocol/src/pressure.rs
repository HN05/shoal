use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The reading that passed its stop level and made load protection stop
/// work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "signal", rename_all = "snake_case")]
pub enum PressureReading {
    /// Memory in use passed its stop level: the machine's RAM, or Shoal's
    /// work against its memory limit.
    InUse {
        of: Measured,
        value: Percent,
        threshold: u8,
    },
    /// Every task stalled on memory past its stop level, for as long as
    /// protection waits for a stall to hold.
    FullStall {
        of: Measured,
        value: Percent,
        threshold: u8,
    },
    /// macOS reported critical memory pressure.
    CriticalLevel,
}

/// Whose memory a reading measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    Machine,
    /// Shoal's work, against `machine.memory_limit`.
    Work,
}

/// A share in percent, as a reading gives it.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "f64", into = "f64")]
pub struct Percent(f64);

impl Percent {
    pub fn value(self) -> f64 {
        self.0
    }

    /// `value`, which the caller keeps finite, for a test's constant.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn for_test(value: f64) -> Self {
        Self(value)
    }
}

impl TryFrom<f64> for Percent {
    type Error = anyhow::Error;

    fn try_from(value: f64) -> anyhow::Result<Self> {
        anyhow::ensure!(
            value.is_finite(),
            "a percent is a finite number, not {value}"
        );
        Ok(Self(value))
    }
}

impl From<Percent> for f64 {
    fn from(percent: Percent) -> Self {
        percent.0
    }
}

// `try_from` admits only finite values, which compare as a total order.
impl Eq for Percent {}

impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1}%", self.0)
    }
}

impl fmt::Display for Measured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Machine => "the machine's",
            Self::Work => "Shoal's work's",
        })
    }
}

impl fmt::Display for PressureReading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse {
                of,
                value,
                threshold,
            } => write!(f, "{of} memory in use at {value}, past {threshold}%"),
            Self::FullStall {
                of,
                value,
                threshold,
            } => write!(f, "{of} full memory stall at {value}, past {threshold}%"),
            Self::CriticalLevel => f.write_str("macOS reports critical pressure"),
        }
    }
}

#[cfg(test)]
mod tests;
