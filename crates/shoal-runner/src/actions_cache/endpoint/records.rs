use shoal_store::{Key, State, Write};

use super::Endpoint;

shoal_store::stored_record! {
    pub(crate) EndpointKind(Endpoint) kind ci_cache_endpoints {
        fn key(_endpoint: &Endpoint) -> Key {
            Key::new(MACHINE)
        }
    }
    schema = crate::SCHEMA;
    writer = EndpointWriter;
    samples = tests::endpoints();
}

const MACHINE: &str = "machine";

pub fn kept(state: &State) -> Option<Endpoint> {
    state.get::<EndpointKind>(&Key::new(MACHINE)).cloned()
}

pub fn keep(tx: &Write<'_>, endpoint: &Endpoint) {
    tx.put(&EndpointWriter::new(), endpoint.clone());
}

#[cfg(test)]
mod tests;
