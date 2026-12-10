use serde::{Deserialize, Deserializer};

use shoal_states::states;

states!(
    CheckState: Variants {
        Pending => "pending",
        Queued => "queued",
        InProgress => "in_progress",
        Waiting => "waiting",
        Requested => "requested",
        Expected => "expected",
        Completed => "completed",
        Success => "success",
        Neutral => "neutral",
        Skipped => "skipped",
        Warning => "warning",
        Failure => "failure",
        Error => "error",
        TimedOut => "timed_out",
        StartupFailure => "startup_failure",
        Cancelled => "cancelled",
        ActionRequired => "action_required",
        Stale => "stale",
    }
);

impl CheckState {
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|state| state.as_str().eq_ignore_ascii_case(text))
    }

    pub fn complete(self) -> bool {
        !matches!(
            self,
            Self::Pending
                | Self::Queued
                | Self::InProgress
                | Self::Waiting
                | Self::Requested
                | Self::Expected
        )
    }

    pub fn failed(self) -> bool {
        matches!(
            self,
            Self::Failure | Self::Error | Self::TimedOut | Self::StartupFailure
        )
    }

    pub fn result(self) -> Option<Self> {
        self.complete().then_some(self)
    }

    pub fn passed(self) -> bool {
        matches!(
            self,
            Self::Success | Self::Neutral | Self::Skipped | Self::Warning
        )
    }
}

/// Saved snapshots spell states as `Success` or `SUCCESS`.
pub fn saved<'de, D: Deserializer<'de>>(deserializer: D) -> Result<CheckState, D::Error> {
    let text = String::deserialize(deserializer)?;
    CheckState::parse(&text)
        .ok_or_else(|| serde::de::Error::custom(format!("unknown CI check state {text}")))
}

#[cfg(test)]
mod tests;
