use super::*;
use shoal_protocol::protocol::operations::Preparation;

fn setup_in(worktree: Option<&str>) -> OperationSpec {
    OperationSpec::Prepare {
        workspace: SpaceSelector::from("work"),
        worktree: worktree.map(|worktree| worktree.to_owned().into()),
        steps: Preparation {
            setup: true,
            ..Default::default()
        },
    }
}

#[test]
fn a_setup_of_a_named_worktree_is_judged_by_its_space_alone() {
    let checks = (
        operation_check(&setup_in(Some("held"))),
        operation_check(&setup_in(None)),
    );

    assert_eq!(
        checks,
        (
            Some(TargetCheck::Space),
            Some(TargetCheck::PreparedWorkspace)
        )
    );
}
