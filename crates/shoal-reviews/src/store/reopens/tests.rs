use super::*;

/// Reopens as their records keep them: one held, one posted.
pub(super) fn reopens() -> Vec<Reopen> {
    vec![
        Reopen {
            review_id: ReviewId(2),
            thread_id: 2,
            number: 1,
            reason: Some("The retry still has no limit".into()),
        },
        Reopen {
            review_id: ReviewId(2),
            thread_id: 1,
            number: 2,
            reason: None,
        },
    ]
}
