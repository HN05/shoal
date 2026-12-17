use std::{fmt, num::ParseIntError, str::FromStr};

macro_rules! forge_number {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug,
            Clone,
            Copy,
            Default,
            PartialEq,
            Eq,
            Hash,
            PartialOrd,
            Ord,
            serde::Serialize,
            serde::Deserialize,
            schemars::JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(u64);

        impl $name {
            pub const fn new(number: u64) -> Self {
                Self(number)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = ParseIntError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.parse().map(Self)
            }
        }

        impl PartialEq<$name> for serde_json::Value {
            fn eq(&self, other: &$name) -> bool {
                *self == other.0
            }
        }

        #[cfg(feature = "rusqlite")]
        impl rusqlite::ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                let number = i64::try_from(self.0)
                    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
                Ok(number.into())
            }
        }

        #[cfg(feature = "rusqlite")]
        impl rusqlite::types::FromSql for $name {
            fn column_result(
                value: rusqlite::types::ValueRef<'_>,
            ) -> rusqlite::types::FromSqlResult<Self> {
                let number = i64::column_result(value)?;
                u64::try_from(number)
                    .map(Self)
                    .map_err(|_| rusqlite::types::FromSqlError::OutOfRange(number))
            }
        }
    };
}

forge_number!(IssueNumber);
forge_number!(PullNumber);
forge_number!(RunId);
forge_number!(
    /// The number a CI run's web URL holds: its number in the repository on
    /// Forgejo, and its ID on forges whose web URLs name runs by ID.
    RunNumber
);
forge_number!(JobId);
forge_number!(RunnerId);
forge_number!(CommentId);
forge_number!(LabelId);

macro_rules! item_selector {
    ($name:ident, $kind:ident) => {
        impl $name {
            pub const fn selector(self) -> shoal_selectors::Selector {
                shoal_selectors::Selector::$kind(shoal_selectors::RepositoryItem {
                    repository: None,
                    number: self.0,
                })
            }
        }
    };
}

item_selector!(IssueNumber, Issue);
item_selector!(PullNumber, Pr);
item_selector!(RunNumber, Ci);

#[cfg(test)]
mod tests;
