//! How a space's row of `pr_cleanup` keeps its PR registration: the watched
//! URLs, or the acknowledged head.
use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::links::pr::{Registration, RegistrationKind};
use shoal_refs::CommitId;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// A space's PR registration, as its row keeps it.
    pub RegistrationRecord(StoredRegistration) in pr_cleanup.record;
    schema = crate::SCHEMA;
    samples = tests::registrations();
}

/// What a row keeps of a [`Registration`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredRegistration {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    urls: Option<Vec<ItemRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merged_head: Option<CommitId>,
    head: Option<CommitId>,
    error: Option<String>,
}

/// The column of `registration`.
pub fn column(registration: &Registration) -> Json<RegistrationRecord> {
    let Registration { kind, error } = registration.clone();
    let (urls, merged_head, head) = match kind {
        RegistrationKind::Watch { urls, merged_head } => (Some(urls), merged_head, None),
        RegistrationKind::Acknowledgement { head } => (None, None, Some(head)),
    };
    Json::new(StoredRegistration {
        urls,
        merged_head,
        head,
        error,
    })
}

/// The registration `text`, a `record` column's JSON, holds; refuses one
/// that holds both or neither of the watched URLs and a head, or URLs that
/// repeat.
pub fn read(text: &str) -> Result<Registration> {
    let StoredRegistration {
        urls,
        merged_head,
        head,
        error,
    } = Json::<RegistrationRecord>::decode(text)?;
    let kind = match (urls, head, merged_head) {
        (Some(urls), None, merged_head) => {
            let unique = urls.iter().collect::<std::collections::HashSet<_>>().len();
            ensure!(
                !urls.is_empty() && unique == urls.len(),
                "invalid PR watches: expected nonempty, unique URLs"
            );
            RegistrationKind::Watch { urls, merged_head }
        }
        (None, Some(head), None) => RegistrationKind::Acknowledgement { head },
        _ => bail!(
            "invalid PR cleanup registration: expected exactly one of a watch URL list or head"
        ),
    };
    Ok(Registration { kind, error })
}

#[cfg(test)]
mod tests;
