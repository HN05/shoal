use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge::ci::runner::RegisteredRunner;
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::Registration;

shoal_store::stored_record! {
    /// A repository's runner registration, which goes with the repository.
    pub(crate) RegistrationKind(StoredRegistration) kind runners {
        const REFERENCES: &'static [Reference<StoredRegistration>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |registration| Some(Key::new(registration.repository_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(registration: &StoredRegistration) -> Key {
            Key::new(registration.repository_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = RegistrationWriter;
    samples = tests::registrations();
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredRegistration {
    repository_id: RepositoryId,
    forge_repository: String,
    /// The repository's runner, on a forge that keeps one.
    runner: Option<StoredRunner>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredRunner {
    id: RunnerId,
    uuid: String,
    token: String,
}

impl StoredRegistration {
    fn of(id: &RepositoryId, registration: &Registration) -> Self {
        Self {
            repository_id: id.clone(),
            forge_repository: registration.forge_repository.clone(),
            runner: (registration.runner.as_ref()).map(|runner| StoredRunner {
                id: runner.id,
                uuid: runner.uuid.clone(),
                token: runner.token.clone(),
            }),
        }
    }

    fn registration(&self) -> Registration {
        Registration {
            forge_repository: self.forge_repository.clone(),
            runner: (self.runner.as_ref()).map(|runner| RegisteredRunner {
                id: runner.id,
                uuid: runner.uuid.clone(),
                token: runner.token.clone(),
            }),
        }
    }
}

/// Keep `registration` as the runner of the repository `id`.
pub fn keep(tx: &Write<'_>, id: &RepositoryId, registration: &Registration) -> Result<()> {
    let stored = StoredRegistration::of(id, registration);
    tx.put(&RegistrationWriter::new(), stored);
    Ok(())
}

pub fn registration(state: &State, id: &RepositoryId) -> Option<Registration> {
    let stored = state.get::<RegistrationKind>(&Key::new(id.as_str()));
    stored.map(StoredRegistration::registration)
}

/// Whether any repository has a runner registered.
pub fn any_registered(state: &State) -> bool {
    state.all::<RegistrationKind>().next().is_some()
}

pub fn forget(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    tx.remove(&RegistrationWriter::new(), &Key::new(id.as_str()));
    Ok(())
}

#[cfg(test)]
mod tests;
