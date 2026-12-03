use super::Reopen;

/// Reopens as their rows keep them: one held, one posted.
pub(super) fn reopens() -> Vec<Reopen> {
    vec![
        Reopen {
            reason: Some("The retry still has no limit".into()),
        },
        Reopen { reason: None },
    ]
}
