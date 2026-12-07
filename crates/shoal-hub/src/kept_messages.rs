//! What the hub keeps as a machine sent it over the link: a link message's
//! wire JSON with the release that wrote it. `docs/design/hub.md` says why
//! these records read only their own release's.
use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// A link message the hub or a machine keeps as it was sent.
    pub KeptMessage(Kept) in hub_outbox.call, hub_queue.call, hub_pool.task,
        hub_repositories.summary, hub_spaces.summary, hub_space_copies.summary;
    schema = crate::SCHEMA;
    samples = tests::kept();
}

/// The release that writes what this machine keeps.
const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// A link message's wire JSON, with the release that wrote it: none for a
/// row written before releases were recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    release: Option<String>,
    message: Value,
}

/// `message` kept as this release writes it.
pub fn keep<T: Serialize>(message: &T) -> Result<Kept> {
    Ok(Kept {
        release: Some(RELEASE.to_owned()),
        message: serde_json::to_value(message)?,
    })
}

/// The message `kept` holds; refused when another release wrote it.
pub fn take<T: DeserializeOwned>(kept: &Kept) -> Result<T> {
    match kept.release.as_deref() {
        Some(RELEASE) => {
            serde_json::from_value(kept.message.clone()).context("a kept link message")
        }
        Some(other) => bail!("Shoal {other} wrote it, and this is Shoal {RELEASE}"),
        None => bail!("a release before Shoal recorded releases wrote it"),
    }
}

/// The column of `message`, as this release writes it.
pub fn column<T: Serialize>(message: &T) -> Result<Json<KeptMessage>> {
    Ok(Json::new(keep(message)?))
}

/// The message the column `kept` holds; refused when another release
/// wrote it.
pub fn read<T: DeserializeOwned>(kept: Json<KeptMessage>) -> Result<T> {
    take(&kept.into_inner())
}

/// The message the JSON text of a kept row holds.
#[cfg(any(test, feature = "test-support"))]
pub fn from_text<T: DeserializeOwned>(text: &str) -> T {
    read(Json::new(Json::<KeptMessage>::decode(text).unwrap())).unwrap()
}

/// `message` kept as `release` wrote it, or as a row written before
/// releases were recorded without one.
#[cfg(test)]
pub fn of_release<T: Serialize>(release: Option<&str>, message: &T) -> Json<KeptMessage> {
    Json::new(kept_by(release, message))
}

/// `message` kept as `release` wrote it, or as one written before releases
/// were recorded without one.
#[cfg(test)]
pub fn kept_by<T: Serialize>(release: Option<&str>, message: &T) -> Kept {
    Kept {
        release: release.map(str::to_owned),
        message: serde_json::to_value(message).unwrap(),
    }
}

#[cfg(test)]
mod tests;
