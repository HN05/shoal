use std::fmt;

use crate::space_names::SpaceSelector;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotFound,
    NameTaken,
    NotReady,
    UnsavedWork,
    NotImported,
    MachineUnreachable,
    StaleRevision,
    MoveInProgress,
    IssueWorked,
    StoppedAgent,
    /// The machine a start goes to is not connected, so the start never
    /// reached it.
    DroppedOut,
    /// A device's token is refused, and its app signs in again.
    SignedOut,
}

#[derive(Debug)]
pub struct Refusal {
    reason: Reason,
    message: String,
    absent: Option<SpaceSelector>,
    cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl Refusal {
    pub fn new(reason: Reason, message: impl fmt::Display) -> Self {
        Self {
            reason,
            message: message.to_string(),
            absent: None,
            cause: None,
        }
    }

    pub fn because(reason: Reason, cause: impl std::error::Error + Send + Sync + 'static) -> Self {
        let refusal = Self::new(reason, &cause);
        Self {
            cause: Some(Box::new(cause)),
            ..refusal
        }
    }

    pub fn absent(selector: &SpaceSelector, message: impl fmt::Display) -> Self {
        Self {
            absent: Some(selector.clone()),
            ..Self::new(Reason::NotFound, message)
        }
    }

    pub fn absent_space(error: &anyhow::Error) -> Option<&SpaceSelector> {
        let refusal = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<Self>())?;
        refusal.absent.as_ref()
    }

    pub fn cause<T: std::error::Error + 'static>(error: &anyhow::Error) -> Option<&T> {
        let refusal = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<Self>())?;
        refusal.cause.as_ref()?.downcast_ref()
    }

    pub fn wrap(reason: Reason, error: anyhow::Error) -> anyhow::Error {
        Self::new(reason, format!("{error:#}")).into()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refusal {}

/// Refuse a decision on `record`, which changed since its decider was shown
/// it, as gone: a later record reusing its number is another one.
pub fn ensure_unchanged(same: bool, record: impl fmt::Display) -> anyhow::Result<()> {
    if same {
        return Ok(());
    }
    let message = format!("{record} changed since it was shown; choose again");
    Err(Refusal::new(Reason::NotFound, message).into())
}

impl Reason {
    pub fn code(self) -> crate::protocol::ErrorCode {
        use crate::protocol::ErrorCode;
        match self {
            Self::NotFound => ErrorCode::NotFound,
            Self::NameTaken => ErrorCode::NameTaken,
            Self::NotReady => ErrorCode::NotReady,
            Self::UnsavedWork => ErrorCode::UnsavedWork,
            Self::NotImported => ErrorCode::NotImported,
            Self::MachineUnreachable => ErrorCode::MachineUnreachable,
            Self::StaleRevision => ErrorCode::StaleRevision,
            Self::MoveInProgress => ErrorCode::MoveInProgress,
            Self::IssueWorked => ErrorCode::IssueWorked,
            Self::StoppedAgent => ErrorCode::StoppedAgent,
            Self::DroppedOut => ErrorCode::DroppedOut,
            Self::SignedOut => ErrorCode::SignedOut,
        }
    }

    pub fn of(error: &anyhow::Error) -> Option<Self> {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<Refusal>())
            .map(|refusal| refusal.reason)
    }
}

#[cfg(test)]
mod tests;
