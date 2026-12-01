use super::*;

#[test]
fn a_branch_entry_names_where_the_branch_is_and_its_workspace() {
    let option = |remote: Option<&str>, workspace: Option<&str>| BranchOption {
        branch: "the-branch".into(),
        name: "topic".into(),
        remote: remote.map(Into::into),
        workspace: workspace.map(Into::into),
    };
    let entries = branch_entries(vec![
        option(None, Some("Fix login")),
        option(Some("upstream"), None),
    ]);
    let labels: Vec<_> = (entries.iter()).map(|(_, label)| label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "topic  (local)  [workspace: Fix login]",
            "upstream/topic  (remote)"
        ]
    );
    assert!(entries.iter().all(|(id, _)| id == "the-branch"));
}
