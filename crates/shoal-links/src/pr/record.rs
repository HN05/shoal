use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::pr::{Registration, RegistrationKind};
use shoal_refs::CommitId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State};

shoal_store::stored_record! {
    pub(crate) RegistrationsKind(StoredRegistration) kind pr_cleanup {
        const REFERENCES: &'static [Reference<StoredRegistration>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |stored| Some(Key::new(stored.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(stored: &StoredRegistration) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredRegistration) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = RegistrationWriter;
    samples = tests::registrations();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRegistration {
    space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    urls: Option<Vec<ItemRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merged_head: Option<CommitId>,
    head: Option<CommitId>,
    error: Option<String>,
}

impl StoredRegistration {
    pub(crate) fn of(id: &SpaceId, registration: &Registration) -> Self {
        let Registration { kind, error } = registration.clone();
        let (urls, merged_head, head) = match kind {
            RegistrationKind::Watch { urls, merged_head } => (Some(urls), merged_head, None),
            RegistrationKind::Acknowledgement { head } => (None, None, Some(head)),
        };
        Self {
            space_id: id.clone(),
            urls,
            merged_head,
            head,
            error,
        }
    }

    pub(crate) fn space_id(&self) -> &SpaceId {
        &self.space_id
    }

    pub(crate) fn read(&self) -> Result<Registration> {
        let kind = match (&self.urls, &self.head, &self.merged_head) {
            (Some(urls), None, merged_head) => {
                let unique = urls.iter().collect::<std::collections::HashSet<_>>().len();
                ensure!(
                    !urls.is_empty() && unique == urls.len(),
                    "invalid PR watches: expected nonempty, unique URLs"
                );
                RegistrationKind::Watch {
                    urls: urls.clone(),
                    merged_head: merged_head.clone(),
                }
            }
            (None, Some(head), None) => RegistrationKind::Acknowledgement { head: head.clone() },
            _ => bail!(
                "invalid PR cleanup registration: expected exactly one of a watch URL list or head"
            ),
        };
        Ok(Registration {
            kind,
            error: self.error.clone(),
        })
    }
}

pub(crate) fn all(state: &State) -> impl Iterator<Item = &StoredRegistration> {
    state.all::<RegistrationsKind>()
}

pub(crate) fn stored<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredRegistration> {
    state.get::<RegistrationsKind>(&Key::new(id.as_str()))
}

#[cfg(any(test, feature = "test-support"))]
pub fn put_json(
    tx: &shoal_store::Write<'_>,
    id: &SpaceId,
    mut record: serde_json::Value,
) -> Result<()> {
    record["space_id"] = serde_json::Value::from(id.as_str());
    tx.put(&RegistrationWriter::new(), serde_json::from_value(record)?);
    Ok(())
}

#[cfg(test)]
mod tests;
