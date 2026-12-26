use std::collections::HashSet;

use super::*;

#[test]
fn a_job_is_new_to_its_failures_until_it_gets_through_or_leaves_the_claims() {
    let stuck = StuckJobs::default();
    let (first, second) = (QueueEntryId::from("first"), QueueEntryId::from("second"));

    assert_eq!(stuck.failed(&first, "dead mount".into()), Failure::New);
    assert_eq!(stuck.failed(&first, "dead mount".into()), Failure::Repeated);
    assert_eq!(stuck.failed(&first, "gone".into()), Failure::Changed);
    assert_eq!(stuck.failed(&second, "gone".into()), Failure::New);

    stuck.passed(&first);
    assert_eq!(stuck.failed(&first, "gone".into()), Failure::New);

    stuck.keep_claimed(&HashSet::from([first.clone()]));
    assert_eq!(stuck.failed(&first, "gone".into()), Failure::Repeated);
    assert_eq!(stuck.failed(&second, "gone".into()), Failure::New);
}
