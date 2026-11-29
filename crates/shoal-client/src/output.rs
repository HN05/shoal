//! What CLI commands print with `--json`: each command but `shoal shell`,
//! whose output a shell reads, prints one of these types or a type of the
//! protocol, so a Rust program that runs `shoal --json` parses its output
//! with Shoal's own types.
use schemars::JsonSchema;
use serde::{Serialize, de::DeserializeOwned};

pub mod acquisition;
pub mod agents;
pub mod alerts;
pub mod approvals;
pub mod batch;
pub mod caffeine;
pub mod catalog;
pub mod cleanup;
pub mod config;
pub mod configured;
pub mod convert;
pub mod create;
pub mod daemon;
pub mod demo;
pub mod download;
pub mod error;
pub mod forge;
pub mod hub;
pub mod inbox;
pub mod items;
pub mod leases;
pub mod menu;
pub mod overviews;
pub mod pause;
pub mod queue;
pub mod removal;
pub mod repositories;
pub mod restore;
pub mod resume;
pub mod skill;
pub mod spaces;
pub mod starts;
pub mod status;
pub mod threads;
pub mod transfer;
pub mod update;
pub mod view;
pub mod workspaces;

/// A type a command prints with `--json`: its JSON reads back as it, and its
/// schema describes the JSON.
pub trait Output: Serialize + DeserializeOwned + JsonSchema {}

impl<T: Serialize + DeserializeOwned + JsonSchema> Output for T {}

/// What a command that prints no JSON declares: it prints text in every
/// format, such as a hook's context, or nothing. No value converts into it,
/// so a command that declares it prints no JSON.
#[derive(Serialize, serde::Deserialize, JsonSchema)]
pub enum Text {}

/// Declare an untagged enum of the types a command prints, which each of
/// them converts into. Put a type that another's JSON also reads as first.
#[macro_export]
macro_rules! one_of {
    (
        $(#[$meta:meta])*
        pub enum $name:ident { $($variant:ident($type:ty)),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
        #[serde(untagged)]
        pub enum $name {
            $($variant($type)),+
        }

        $(
            impl From<$type> for $name {
                fn from(value: $type) -> Self {
                    Self::$variant(value)
                }
            }
        )+
    };
}
pub use one_of;

/// `value` as one line of JSON, which a development build checks reads back
/// as the same value, as a program reading the output parses it.
pub fn json<T: Output>(value: &T) -> serde_json::Result<String> {
    let text = serde_json::to_string(value)?;
    if cfg!(debug_assertions) {
        let parsed: T = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("output does not read back: {error}: {text}"));
        assert_eq!(
            serde_json::to_value(&parsed)?,
            serde_json::from_str::<serde_json::Value>(&text)?,
            "output reads back as other JSON"
        );
    }
    Ok(text)
}
