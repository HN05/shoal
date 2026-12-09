use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A setting's value: as written, `{ env = "<variable>" }` or
/// `{ cmd = ["<program>", ...] }`, which `on` runs on the machine of the hub
/// it names.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(
    untagged,
    deny_unknown_fields,
    expecting = "a value, { env = \"<variable>\" } naming the variable that holds it, or { cmd = [\"<program>\", ...] } printing it, with on = \"<machine>\" to run it there"
)]
pub enum Value {
    Written(String),
    Env {
        env: String,
    },
    Cmd {
        cmd: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<String>,
    },
}

/// A value as written never shows in what Shoal prints.
impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Written(_) => f.write_str("Written(..)"),
            Self::Env { env } => f.debug_struct("Env").field("env", env).finish(),
            Self::Cmd { cmd, on } => (f.debug_struct("Cmd"))
                .field("cmd", cmd)
                .field("on", on)
                .finish(),
        }
    }
}

impl Value {
    pub fn runs_command(&self) -> bool {
        matches!(self, Self::Cmd { .. })
    }

    pub fn on(&self) -> Option<&str> {
        match self {
            Self::Cmd { on, .. } => on.as_deref(),
            _ => None,
        }
    }

    /// The value as a record that binds it keeps it, such as an approval
    /// of a secret: a written one stands as its SHA-256 digest, so no
    /// record holds it.
    pub fn recorded(&self) -> Self {
        match self {
            Self::Written(value) => {
                use sha2::Digest;
                let digest = sha2::Sha256::digest(value.as_bytes());
                Self::Written(format!("sha256:{}", hex::encode(digest)))
            }
            value => value.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueKey {
    Secret {
        name: String,
        source: crate::approvals::SecretSpecification,
    },
    ProxyKey {
        key: Value,
    },
}

/// The value the daemon read for a [`ValueKey`], which never shows in what
/// Shoal prints.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Resolved(pub String);

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Resolved(..)")
    }
}

#[cfg(test)]
mod tests;
