use super::*;

/// An entry recorded for a thread whose text files made two versions, and
/// one of files without versions.
pub(super) fn samples() -> Vec<Indexed> {
    let entry = |sequence, first, last, thread, made_at| Indexed {
        sequence: Sequence::new(sequence),
        space: "work".into(),
        repository: "repo".into(),
        first,
        last,
        thread,
        made_at: UnixTime::from_seconds(made_at),
        blobs: Vec::new(),
    };
    vec![
        Indexed {
            blobs: vec![
                "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into(),
                "5716ca5987cbf97d6bb54920bea6adde242d87e6".into(),
            ],
            ..entry(1, 1, 3, Some(1), 1_795_721_037)
        },
        entry(2, 4, 4, None, 1_795_721_100),
    ]
}
