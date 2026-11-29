use shoal_protocol::test_support;

use super::Waiting;

/// Queued runs' launches as their rows keep them, which take every part of
/// their shape.
pub(super) fn waiting() -> Vec<Waiting> {
    let keys = [Some("issue-12".to_owned()), None].into_iter().cycle();
    (test_support::launches().into_iter().zip(keys))
        .map(|(launch, key)| Waiting { launch, key })
        .collect()
}
