#[test]
fn a_place_plan_reads_and_writes_back_unchanged() {
    let planned = r#"{"space":"19d40cc0-b385-4221-a22c-bc3daa9f5ea7","queue_entry":"entry","handoff":{"preparation":"operation"}}"#;
    let plan: super::PlacePlan = serde_json::from_str(planned).expect("the place plan parses");
    assert_eq!(plan.queue_entry, Some("entry".into()));
    let preparation = plan
        .handoff
        .as_ref()
        .and_then(|handoff| handoff.preparation.as_deref());
    assert_eq!(preparation, Some("operation"));
    assert_eq!(serde_json::to_string(&plan).unwrap(), planned);
}

#[test]
fn a_creation_at_a_commit_is_settled_and_opens_at_its_base() {
    let creation = super::Creation {
        base: Some("v1.2".into()),
        at_commit: true,
        ..Default::default()
    };
    assert!(!creation.unsettled());
    let opening = creation.opening().unwrap();
    assert_eq!(
        opening.start,
        crate::protocol::operations::WorkspaceStart::Commit
    );
    assert_eq!(opening.base.as_deref(), Some("v1.2"));
}
