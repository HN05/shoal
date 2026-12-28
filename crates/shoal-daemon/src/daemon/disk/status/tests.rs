use super::*;

fn low(cleanup_exhausted: bool) -> DiskStatus {
    DiskStatus {
        machine: "desk".into(),
        path: "/home".into(),
        problem: DiskProblem::LowSpace,
        free_bytes: Some(2 << 30),
        reopen_bytes: 5 << 30,
        cleanup_exhausted,
    }
}

#[test]
fn an_agent_reads_that_cleanup_fell_short_and_only_the_owner_what_to_free() {
    let (before, after) = (news(&low(false)), news(&low(true)));
    assert_ne!(before.message, after.message);
    assert_eq!(before.owner_step, None);
    let message = &after.message;
    assert!(message.ends_with("Cleanup fell short."), "{message}");
    assert!(!message.contains("more"), "{message}");
    let owners = after.owners_copy().message.clone();
    assert!(
        owners.ends_with("Cleanup fell short. Free 3.0 GiB more."),
        "{owners}"
    );
}
