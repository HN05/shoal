//! Commit and branch name types, so a commit passed where a branch belongs
//! does not compile, and the syntax of a branch name. Neither type validates
//! the text it holds. A revision expression, such as `HEAD` or
//! `origin/main`, is neither and stays text.

macro_rules! text_ref {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug,
            Clone,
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
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<std::ffi::OsStr> for $name {
            fn as_ref(&self) -> &std::ffi::OsStr {
                self.0.as_ref()
            }
        }

        impl std::borrow::Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        /// The text, padded to the width a format asks for.
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.pad(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(text: String) -> Self {
                Self(text)
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                Self(text.to_owned())
            }
        }

        impl std::str::FromStr for $name {
            type Err = std::convert::Infallible;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Ok(Self(text.to_owned()))
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }

        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                &self.0 == other
            }
        }

        impl PartialEq<$name> for str {
            fn eq(&self, other: &$name) -> bool {
                self == other.0
            }
        }

        impl PartialEq<$name> for &str {
            fn eq(&self, other: &$name) -> bool {
                *self == other.0
            }
        }

        impl PartialEq<$name> for String {
            fn eq(&self, other: &$name) -> bool {
                *self == other.0
            }
        }

        #[cfg(feature = "rusqlite")]
        impl rusqlite::types::ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                self.0.to_sql()
            }
        }

        #[cfg(feature = "rusqlite")]
        impl rusqlite::types::FromSql for $name {
            fn column_result(
                value: rusqlite::types::ValueRef<'_>,
            ) -> rusqlite::types::FromSqlResult<Self> {
                String::column_result(value).map(Self)
            }
        }
    };
}

text_ref!(
    /// A commit's full object name, as Git or the forge reported it.
    CommitId
);

impl CommitId {
    /// The first 12 characters, as a reader sees the commit.
    pub fn short(&self) -> &str {
        self.abbreviated(12)
    }

    /// The first `len` characters, or the whole name when it is shorter.
    pub fn abbreviated(&self, len: usize) -> &str {
        self.0.get(..len).unwrap_or(&self.0)
    }
}

text_ref!(
    /// A branch's short name, such as `main`: never `refs/heads/main` or a
    /// remote-tracking name such as `origin/main`.
    BranchName
);

/// A name [`check_branch_name`] refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidBranchName(pub String);

impl std::fmt::Display for InvalidBranchName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = &self.0;
        write!(
            f,
            "'{name}' is not a valid Git branch name; use a literal branch name"
        )
    }
}

impl std::error::Error for InvalidBranchName {}

/// Refuse `name` unless it is a literal Git branch name, as `git
/// check-ref-format --branch` checks one, without starting Git. Revision
/// syntax such as `@{-1}` is refused rather than expanded, and the reserved
/// `HEAD` is accepted, since a new branch takes its `HEAD-2` conflict
/// spelling.
pub fn check_branch_name(name: &str) -> Result<(), InvalidBranchName> {
    match name == "HEAD" || is_branch_name(name) {
        true => Ok(()),
        false => Err(InvalidBranchName(name.to_owned())),
    }
}

/// Whether `refs/heads/<name>` is a ref name Git accepts and `name` does not
/// read as an option.
fn is_branch_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .bytes()
            .any(|byte| byte.is_ascii_control() || b" ~^:?*[\\".contains(&byte))
        && name.split('/').all(|component| {
            !component.is_empty() && !component.starts_with('.') && !component.ends_with(".lock")
        })
}

#[cfg(feature = "test-support")]
pub mod test_support;
#[cfg(test)]
mod tests;
