use std::path::Path;

use super::Holder;
use crate::model::SpaceTask;

#[test]
fn a_workspace_and_a_jobs_task_space_hold_leases_and_a_chat_holds_none() {
    let workspace = shoal_protocol::test_support::workspace("w1", "r1", "fix", Path::new("/w"));
    let held = Holder::of(workspace.into()).unwrap();
    assert!(held.workspace().is_some());

    let mut job = shoal_protocol::test_support::chat("j1", Some("r1"), "chat", Path::new("/r"));
    job.instead.task = Some(SpaceTask::CiJob);
    let held = Holder::of(job).unwrap();
    assert!(held.workspace().is_none());
    assert_eq!(held.repository_id().map(|id| id.as_str()), Some("r1"));

    let chat = shoal_protocol::test_support::chat("c1", Some("r1"), "chat", Path::new("/r"));
    assert!(Holder::of(chat).is_err());
}
