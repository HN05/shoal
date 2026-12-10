use super::StoredBlocker;
use crate::state::BlockerKind;

/// Blockers as their records keep them: one of each kind, on two entries.
pub(crate) fn samples() -> Vec<StoredBlocker> {
    let blocker = |entry: &str, number, kind, target: &str| StoredBlocker {
        entry_id: entry.to_owned().into(),
        number,
        kind,
        target: target.to_owned(),
    };
    vec![
        blocker("entry-0", 1, BlockerKind::Space, "space-0"),
        blocker("entry-0", 2, BlockerKind::Launch, "entry-1"),
        blocker(
            "entry-0",
            3,
            BlockerKind::Issue,
            "https://forge.example/o/r/issues/1",
        ),
        blocker(
            "entry-1",
            4,
            BlockerKind::Pr,
            "https://forge.example/o/r/pulls/2",
        ),
        blocker(
            "entry-1",
            5,
            BlockerKind::CiRun,
            "https://forge.example/o/r/actions/runs/3",
        ),
        blocker("entry-1", 6, BlockerKind::Setup, "space-1"),
    ]
}
