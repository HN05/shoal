use shoal_store::{Key, State, Write};

use super::Endpoint;

shoal_store::stored_record! {
    /// Where the machine's cache server listens and its secret, which
    /// outlive a restart.
    pub(crate) EndpointKind(Endpoint) kind ci_cache_endpoints {
        fn key(_endpoint: &Endpoint) -> Key {
            Key::new(MACHINE)
        }
    }
    schema = crate::SCHEMA;
    writer = EndpointWriter;
    samples = tests::endpoints();
}

/// The key of the one endpoint a machine's store keeps.
const MACHINE: &str = "machine";

/// The endpoint the store kept, if the server listened before.
pub fn kept(state: &State) -> Option<Endpoint> {
    state.get::<EndpointKind>(&Key::new(MACHINE)).cloned()
}

pub fn keep(tx: &Write<'_>, endpoint: &Endpoint) {
    tx.put(&EndpointWriter::new(), endpoint.clone());
}

#[cfg(test)]
mod tests;
