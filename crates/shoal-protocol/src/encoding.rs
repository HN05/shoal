//! The binary encoding of the daemon's wires: MessagePack with structs as
//! maps of their named fields, so every serde attribute the protocol's types
//! use keeps the meaning it has in JSON. `docs/design/hub.md` says why the
//! wires use MessagePack.
use serde::{Serialize, de::DeserializeOwned};

/// The MessagePack of `value`.
///
/// The encoding tells serde it is human-readable, as JSON is, so a type that
/// writes itself differently for a binary format, such as a UUID, writes the
/// same text it does in JSON. A byte field that should go as raw bytes says
/// so with `serde_bytes`.
pub fn encode(value: &(impl Serialize + ?Sized)) -> Result<Vec<u8>, rmp_serde::encode::Error> {
    let mut bytes = Vec::new();
    let mut serializer = rmp_serde::Serializer::new(&mut bytes)
        .with_struct_map()
        .with_human_readable();
    value.serialize(&mut serializer)?;
    Ok(bytes)
}

/// The value whose MessagePack `bytes` holds, as [`encode`] wrote it.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, rmp_serde::decode::Error> {
    let mut deserializer = rmp_serde::Deserializer::from_read_ref(bytes).with_human_readable();
    T::deserialize(&mut deserializer)
}

#[cfg(test)]
mod tests;
