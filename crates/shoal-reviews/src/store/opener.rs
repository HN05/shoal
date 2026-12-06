//! Who opens a review, as its row keeps it: a reviewer, with the space it
//! runs in and its agent, the user, or a space that writes it.
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use shoal_ids::space_ids::SpaceId;

use crate::agent::Agent;

/// Who opens a new review.
pub(crate) enum Opener<'a> {
    /// The reviewer in the space `space`, which runs `agent`.
    Reviewer {
        space: &'a SpaceId,
        agent: &'a Agent,
    },
    User,
    Space(&'a SpaceId),
}

impl Opener<'_> {
    pub(super) fn kind(&self) -> OpenerKind {
        match self {
            Self::Reviewer { .. } => OpenerKind::Reviewer,
            Self::User => OpenerKind::User,
            Self::Space(_) => OpenerKind::Space,
        }
    }

    /// The space that writes it, space 0 for the user.
    pub(super) fn space(&self) -> SpaceId {
        match self {
            Self::Reviewer { space, .. } | Self::Space(space) => (*space).clone(),
            Self::User => SpaceId::root(),
        }
    }

    /// The agent of a reviewer, none for any other writer.
    pub(super) fn agent(&self) -> Option<&Agent> {
        match self {
            Self::Reviewer { agent, .. } => Some(agent),
            Self::User | Self::Space(_) => None,
        }
    }
}

/// The `opener` column: who writes a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenerKind {
    Reviewer,
    User,
    Space,
}

impl OpenerKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::User => "user",
            Self::Space => "space",
        }
    }
}

impl ToSql for OpenerKind {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for OpenerKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "reviewer" => Ok(Self::Reviewer),
            "user" => Ok(Self::User),
            "space" => Ok(Self::Space),
            other => Err(FromSqlError::Other(
                format!("{other:?} is no review's opener").into(),
            )),
        }
    }
}
