use super::*;

fn merged(method: MergeMethod) -> MergedWorktree {
    let worktree = |number: u32, branch: &str| shoal_protocol::model::WorktreeRef {
        id: format!("worktree-{number}").into(),
        number: number.to_string().parse().unwrap(),
        path: format!("/work/{branch}").into(),
        branch: Some(branch.into()),
    };
    MergedWorktree {
        worktree: worktree(12, "fix"),
        into: worktree(3, "release"),
        branch: "fix".into(),
        into_branch: "release".into(),
        method,
        commit: "abc123".into(),
        commits: vec!["abc123 Fix it".into()],
        updated: true,
        fast_forward: false,
        carried: Vec::new(),
    }
}

#[test]
fn a_report_says_how_the_branch_merged_and_where() {
    let reports = [MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase]
        .map(|method| report(&merged(method)));
    assert_eq!(
        reports,
        [
            "Merged fix into release in worktree 3 (abc123)",
            "Squashed fix into release in worktree 3 (abc123)",
            "Rebased fix onto release in worktree 3 (abc123)",
        ]
    );
    let fast_forward = MergedWorktree {
        fast_forward: true,
        ..merged(MergeMethod::Merge)
    };
    assert_eq!(
        report(&fast_forward),
        "Fast-forwarded release to fix in worktree 3 (abc123)"
    );
}

#[test]
fn a_report_lists_the_files_that_came_along_without_a_commit() {
    let carried = MergedWorktree {
        updated: false,
        carried: vec!["notes".into(), "todo".into()],
        ..merged(MergeMethod::Merge)
    };
    assert_eq!(
        report(&carried),
        "release already contains fix (abc123)\nUncommitted files carried over: notes, todo"
    );
}
