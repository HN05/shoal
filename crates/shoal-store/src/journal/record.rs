use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use shoal_protocol::events::ShoalEventKind;
use shoal_protocol::events::{EventDetails, FileEventDetails, FileEventKind, ShoalEventDetails};

crate::stored_record! {
    pub EventRecord(JournalRecord) in log.journal;
    samples = tests::samples();
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum JournalRecord {
    File(Box<FileEventDetails>),
    Shoal(ShoalEventDetails),
    Space(Box<EventDetails>),
}

impl<'de> Deserialize<'de> for JournalRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Decoded as the kind says, so that a failure names what the record
        // lacks rather than that no kind matched.
        let record = serde_json::Value::deserialize(deserializer)?;
        let kind = record.get("kind").unwrap_or(&serde_json::Value::Null);
        let decoded = if FileEventKind::deserialize(kind).is_ok() {
            serde_json::from_value(record).map(Self::File)
        } else if ShoalEventKind::deserialize(kind).is_ok() {
            serde_json::from_value(record).map(Self::Shoal)
        } else {
            serde_json::from_value(record).map(Self::Space)
        };
        decoded.map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests;
