use super::*;

/// Claims as their records keep them: an exclusive one over two subjects,
/// and a shared one of each other kind.
pub(super) fn claims() -> Vec<StoredClaim> {
    let first = StoredClaim {
        id: ClaimId::new(1),
        kind: ClaimKind::ALL[0],
        mode: ClaimMode::Exclusive,
        subjects: vec!["one".into(), "two".into()],
        daemon_run: "run".into(),
    };
    let others = (ClaimKind::ALL.iter().skip(1).zip(2..)).map(|(&kind, id)| StoredClaim {
        id: ClaimId::new(id),
        kind,
        mode: ClaimMode::Shared,
        subjects: vec![kind.as_str().to_owned()],
        daemon_run: "run".into(),
    });
    std::iter::once(first).chain(others).collect()
}
