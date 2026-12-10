use super::*;

/// A queued entry of `kind`, for `execution`, asking for `model`.
fn row(kind: QueueKind, execution: Option<&str>, model: Option<&str>) -> QueuedRow {
    QueuedRow {
        id: QueueEntryId::from("q1".to_owned()),
        repository: None,
        kind,
        execution: execution.map(ExecutionId::from),
        workspace: None,
        started_here: true,
        automatic: false,
        by_user: false,
        job: None,
        mode: None,
        agent: "claude".into(),
        model: model.map(str::to_owned),
        moving: false,
        blocked: false,
        at_once: false,
        queued_at: crate::time::UnixTime::from_seconds(0),
    }
}

#[test]
fn a_restore_asks_for_the_model_its_agent_ran_with_and_a_launch_for_its_own() {
    let ran = HashMap::from([(ExecutionId::from("stopped"), "sonnet".to_owned())]);
    let restore = row(QueueKind::Restore, Some("stopped"), None);
    assert_eq!(
        requested_model(&restore, &ran).model.as_deref(),
        Some("sonnet")
    );
    let unrecorded = row(QueueKind::Restore, Some("other"), None);
    assert_eq!(requested_model(&unrecorded, &ran).model, None);
    let launch = row(QueueKind::Launch, None, Some("opus"));
    assert_eq!(
        requested_model(&launch, &ran).model.as_deref(),
        Some("opus")
    );
}
