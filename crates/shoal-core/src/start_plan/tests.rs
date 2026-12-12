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
