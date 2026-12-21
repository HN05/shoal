use super::*;
use shoal_protocol::test_support;

fn on_topic(repo: &str) -> Workspace {
    let directory = std::path::Path::new("/tmp/topic");
    test_support::workspace("w1", repo, "topic", directory)
}

#[test]
fn a_branch_option_names_the_branch_as_the_launch_takes_it() {
    let repository: RepositoryId = "repo".into();
    let local = Branch {
        name: "topic".parse().unwrap(),
        remote: None,
    };
    let workspaces = [on_topic("repo")];
    let option = branch_option(local, &repository, &workspaces);
    assert_eq!(option.branch, "topic");
    assert_eq!(
        option.workspace.as_deref(),
        Some(workspaces[0].name.as_str())
    );
    let remote = Branch {
        name: "coworker/topic".parse().unwrap(),
        remote: Some("upstream".into()),
    };
    let option = branch_option(remote, &repository, &workspaces);
    assert_eq!(option.branch, "refs/remotes/upstream/coworker/topic");
    assert_eq!(option.workspace, None);
    let elsewhere = branch_option(
        Branch {
            name: "topic".parse().unwrap(),
            remote: None,
        },
        &repository,
        &[on_topic("other")],
    );
    assert_eq!(elsewhere.workspace, None);
}
