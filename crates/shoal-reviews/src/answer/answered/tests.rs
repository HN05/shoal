use super::*;

fn post(thread: i64, post: i64) -> AwaitedPost {
    AwaitedPost { thread, post }
}

#[test]
fn a_post_the_reviewer_ran_for_waits_for_no_other_run_until_a_newer_one_waits() {
    let answered = HashSet::from([post(1, 10), post(2, 20)]);
    let awaited = [post(1, 10), post(2, 21), post(3, 30)];
    assert_eq!(unanswered(&awaited, &answered), [post(2, 21), post(3, 30)]);
    assert_eq!(no_longer_awaited(&answered, &awaited), [post(2, 20)]);
}

/// Answered posts' threads as their rows keep them.
pub(super) fn answered_posts() -> Vec<Answered> {
    vec![Answered { thread_id: 3 }]
}
