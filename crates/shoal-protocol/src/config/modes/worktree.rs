use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

const BY_AGENT: &str = "agent";

/// Whether a mode's agent works in a worktree, and who opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeWorktree {
    /// `true`: the start opens it.
    AtStart,
    /// `"agent"`: the agent adds it once it knows the work.
    ByAgent,
    /// `false`: a chat, in its repository's checkout.
    None,
}

impl ModeWorktree {
    /// Whoever opens it, so a start goes only where the repository's
    /// worktrees are kept.
    pub fn works_in_one(self) -> bool {
        match self {
            Self::AtStart | Self::ByAgent => true,
            Self::None => false,
        }
    }
}

impl Serialize for ModeWorktree {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::AtStart => serializer.serialize_bool(true),
            Self::ByAgent => serializer.serialize_str(BY_AGENT),
            Self::None => serializer.serialize_bool(false),
        }
    }
}

impl<'de> Deserialize<'de> for ModeWorktree {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Visitor)
    }
}

struct Visitor;

impl de::Visitor<'_> for Visitor {
    type Value = ModeWorktree;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "true, {BY_AGENT:?} or false")
    }

    fn visit_bool<E: de::Error>(self, opens: bool) -> Result<ModeWorktree, E> {
        Ok(match opens {
            true => ModeWorktree::AtStart,
            false => ModeWorktree::None,
        })
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<ModeWorktree, E> {
        match text {
            BY_AGENT => Ok(ModeWorktree::ByAgent),
            _ => Err(E::invalid_value(de::Unexpected::Str(text), &self)),
        }
    }
}
