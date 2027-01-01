use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::{KeptCopy, SentFile};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredFile {
    id: i64,
    space: SpaceId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(flatten)]
    copy: KeptCopy,
}

pub(super) fn stored(files: &[SentFile]) -> Vec<StoredFile> {
    let stored = files.iter().cloned().map(|file| {
        let SentFile {
            id,
            space,
            name,
            title,
            copy,
        } = file;
        StoredFile {
            id,
            space,
            name,
            title,
            copy,
        }
    });
    stored.collect()
}

pub(super) fn sent(stored: &[StoredFile]) -> Vec<SentFile> {
    let files = stored.iter().cloned().map(|file| {
        let StoredFile {
            id,
            space,
            name,
            title,
            copy,
        } = file;
        SentFile {
            id,
            space,
            name,
            title,
            copy,
        }
    });
    files.collect()
}
