//! Commit and branch name types, so a commit passed where a branch belongs
//! does not compile, and the syntax of a branch name.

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
        )]
        #[serde(transparent)]
        pub struct $name(String);

        // By hand: schemars' derive inlines a transparent newtype without a doc, and the
        // output schemas, with the Python package built from them, name this type.
        impl schemars::JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn schema_id() -> std::borrow::Cow<'static, str> {
                concat!(module_path!(), "::", stringify!($name)).into()
            }

            fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
                <String as schemars::JsonSchema>::json_schema(generator)
            }
        }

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

text_ref!(CommitId);

impl CommitId {
    pub fn short(&self) -> &str {
        self.abbreviated(12)
    }

    pub fn abbreviated(&self, len: usize) -> &str {
        self.0.get(..len).unwrap_or(&self.0)
    }
}

text_ref!(
    /// A short name, such as `main`: never `refs/heads/main` or
    /// `origin/main`. It holds whatever text it is given.
    BranchName
);

const MERGE_QUEUE_BRANCHES: &str = "shoal/queue/";

/// The branch that holds the merge queue's candidate for `default_branch`.
pub fn merge_queue_branch(default_branch: &BranchName) -> BranchName {
    BranchName::from(format!("{MERGE_QUEUE_BRANCHES}{default_branch}"))
}

/// Whether the branch `name` is a merge queue's, which only the queue changes.
pub fn is_merge_queue_branch(name: &str) -> bool {
    name.starts_with(MERGE_QUEUE_BRANCHES)
}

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

/// Refuses `name` unless `git check-ref-format --branch` accepts it as a
/// literal branch name. It accepts the reserved `HEAD`, since a new branch
/// takes its `HEAD-2` conflict spelling.
pub fn check_branch_name(name: &str) -> Result<(), InvalidBranchName> {
    match name == "HEAD" || is_branch_name(name) {
        true => Ok(()),
        false => Err(InvalidBranchName(name.to_owned())),
    }
}

/// Git treats `@` as HEAD. Reserve full object IDs for both hash formats
/// regardless of the repository's current format.
pub fn is_reserved_branch_name(name: &str) -> bool {
    matches!(name, "HEAD" | "@")
        || (matches!(name.len(), 40 | 64) && name.bytes().all(|c| c.is_ascii_hexdigit()))
}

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
