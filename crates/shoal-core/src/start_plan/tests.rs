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

#[test]
fn an_agent_opens_only_a_new_branch_its_issue_alone_names() {
    use super::Creation;
    let named = || Creation {
        branch: Some("7-fix".into()),
        base: Some("release".into()),
        ..Creation::default()
    };
    assert!(named().agent_can_open());
    let left = named().left_to_agent();
    assert!(left.unsettled());
    assert_eq!(left.base.as_deref(), Some("release"));

    let options = crate::protocol::CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    let decided = [
        ("no branch", Creation::default()),
        (
            "--branch",
            Creation {
                typed: true,
                ..named()
            },
        ),
        (
            "--path",
            Creation {
                path: Some("/work".into()),
                ..named()
            },
        ),
        (
            "--git-profile",
            Creation {
                git_profile: Some("work".into()),
                ..named()
            },
        ),
        ("--skip-setup", Creation { options, ..named() }),
        (
            "a copy",
            Creation {
                files: Some("abc".into()),
                ..named()
            },
        ),
        (
            "a commit",
            Creation {
                at_commit: true,
                ..named()
            },
        ),
        (
            "an existing branch",
            Creation {
                branch: None,
                existing: Some("fix".into()),
                ..named()
            },
        ),
    ];
    for (named, creation) in decided {
        assert!(!creation.agent_can_open(), "{named}");
    }
}
