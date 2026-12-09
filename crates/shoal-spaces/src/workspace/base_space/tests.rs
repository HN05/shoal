use super::*;
use shoal_protocol::model::Checkout;
use shoal_protocol::test_support;

fn ready() -> Workspace {
    test_support::workspace("api", "repo", "api-branch", "/work/api".as_ref())
}

#[test]
fn a_ready_workspace_gives_its_branch() {
    let space = test_support::space(&ready());
    assert_eq!(
        base_branch(Some(space)),
        BaseBranch::Ready("api-branch".into())
    );
}

#[test]
fn a_workspace_without_its_worktree_waits() {
    let mut pending = ready();
    pending.checkout = Checkout::UNRECORDED;
    let space = test_support::space(&pending);
    assert_eq!(
        base_branch(Some(space)),
        BaseBranch::Waiting("api-branch".into())
    );
}

#[test]
fn a_chat_waits_until_it_becomes_a_workspace() {
    let chat = test_support::chat("notes", Some("repo"), "chat", "/repo".as_ref());
    assert_eq!(base_branch(Some(chat)), BaseBranch::Waiting("notes".into()));
}

#[test]
fn a_removed_space_is_gone() {
    assert_eq!(base_branch(None), BaseBranch::Gone);
}
