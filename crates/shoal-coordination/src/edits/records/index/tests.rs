use super::*;

/// An entry whose text files made two versions, and one of files without
/// versions.
pub(super) fn samples() -> Vec<StoredIndex> {
    vec![
        StoredIndex {
            blobs: vec![
                "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into(),
                "5716ca5987cbf97d6bb54920bea6adde242d87e6".into(),
            ],
        },
        StoredIndex { blobs: Vec::new() },
    ]
}
