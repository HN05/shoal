use super::*;

#[test]
fn confirmation_lists_each_branch_with_its_head() {
    let target = |name: &str, head: &str| BranchTarget {
        repository_id: "repo".into(),
        branch: name.into(),
        head: head.into(),
    };
    let prompt = question(&[
        target("first", "1234567890"),
        target("second", "abcdef1234"),
    ]);
    assert!(prompt.contains("first  1234567"), "{prompt}");
    assert!(prompt.contains("second  abcdef1"), "{prompt}");
}
