use shoal_protocol::subscriptions::records::{ActivityState, Record};

use super::{Status, status};
use crate::fixtures::{approval, model_with, post, space, thread, with_agent, workspace};

fn status_with(state: Option<ActivityState>, others: Vec<Record>) -> Status {
    let mut record = workspace("w1", 1, "fix", 0);
    if let Some(state) = state {
        record = with_agent(record, state, 10);
    }
    let mut records = vec![space(record.clone())];
    records.extend(others);
    status(&record, &model_with(records).replica)
}

#[test]
fn what_needs_the_user_outranks_what_the_agent_does() {
    let asking = Record::Thread(Box::new(thread(
        "w1",
        1,
        1,
        true,
        vec![post(1, "space", "A?", 0)],
    )));
    let deciding = Record::Approval(Box::new(approval("w1", 1, 2)));
    let working = Some(ActivityState::Working);
    assert_eq!(
        status_with(working, vec![asking.clone(), deciding]),
        Status::PendingApproval
    );
    assert_eq!(status_with(working, vec![asking]), Status::AwaitingInput);
    assert_eq!(
        status_with(Some(ActivityState::Waiting), Vec::new()),
        Status::AwaitingInput
    );
}

#[test]
fn a_thread_the_space_holds_needs_nothing_of_the_user() {
    let answered = Record::Thread(Box::new(thread("w1", 1, 1, false, Vec::new())));
    assert_eq!(status_with(None, vec![answered]), Status::Idle);
}

#[test]
fn the_agents_activity_gives_the_status_otherwise() {
    let cases = [
        (ActivityState::Failed, Status::Failed),
        (ActivityState::Working, Status::Working),
        (ActivityState::Starting, Status::Working),
        (ActivityState::Queued, Status::Queued),
        (ActivityState::Stopped, Status::Stopped),
        (ActivityState::Idle, Status::Idle),
    ];
    for (state, expected) in cases {
        assert_eq!(status_with(Some(state), Vec::new()), expected, "{state:?}");
    }
}

#[test]
fn finished_work_shows_as_done() {
    let mut record = workspace("w1", 1, "fix", 0);
    record.space.completion = Some(shoal_protocol::test_support::completion());
    let model = model_with(vec![space(record.clone())]);
    assert_eq!(status(&record, &model.replica), Status::Done);
}
