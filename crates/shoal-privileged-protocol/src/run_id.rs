use std::fmt;

use serde::{Deserialize, Serialize};

const MAX_LENGTH: usize = 64;

/// The caller's name for one run of an operation, which it sends again to
/// retry that run. A record the run creates keeps it as its own name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RunId(String);

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidRunId;

impl fmt::Display for InvalidRunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a run's ID has 1 to {MAX_LENGTH} lowercase letters, digits and hyphens"
        )
    }
}

impl std::error::Error for InvalidRunId {}

impl TryFrom<String> for RunId {
    type Error = InvalidRunId;

    fn try_from(id: String) -> Result<Self, InvalidRunId> {
        let allowed = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
        match (1..=MAX_LENGTH).contains(&id.len()) && id.bytes().all(allowed) {
            true => Ok(Self(id)),
            false => Err(InvalidRunId),
        }
    }
}

impl From<RunId> for String {
    fn from(id: RunId) -> Self {
        id.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_short_and_plain() {
        let parse = |id: &str| RunId::try_from(id.to_owned());

        assert!(parse("0f4c-1").is_ok());
        assert!(parse(&"a".repeat(MAX_LENGTH)).is_ok());
        for refused in ["", "../x", "A", "a b", "a\n", &"a".repeat(MAX_LENGTH + 1)] {
            assert_eq!(parse(refused), Err(InvalidRunId), "{refused:?}");
        }
    }
}
