use super::*;

/// The launch and dialogue of the round after `answer`, from a launch that
/// names nothing.
fn answered(answer: Answer) -> (Launch, Dialogue) {
    let (mut launch, mut dialogue) = (Launch::default(), Dialogue::default());
    answer.apply(&mut launch, &mut dialogue);
    (launch, dialogue)
}

#[test]
fn a_picked_item_names_the_issue_or_pr_by_its_number() {
    let (launch, _) = answered(Answer::Item(ItemKind::Issue, 7));
    assert_eq!(launch.issue, Some(named(7)));
    let (launch, _) = answered(Answer::Item(ItemKind::Pr, 12));
    assert_eq!((launch.pr, launch.issue), (Some(named(12)), None));
}

/// An issue or PR picked as the source is picked among the open ones next,
/// as `--issue` or `--pr` without a value asks.
#[test]
fn an_item_source_asks_for_the_item_next() {
    let (launch, _) = answered(Answer::SourceItem(ItemKind::Issue));
    assert_eq!(launch.issue, Some(ItemChoice::Pick));
    let (launch, _) = answered(Answer::SourceItem(ItemKind::Pr));
    assert_eq!(launch.pr, Some(ItemChoice::Pick));
}

/// A new branch names nothing in the launch, so only the dialogue keeps
/// that it was picked.
#[test]
fn a_new_branch_is_kept_by_the_dialogue() {
    let (launch, dialogue) = answered(Answer::Source(PickedSource::NewBranch));
    assert_eq!(dialogue.source, Some(PickedSource::NewBranch));
    assert_eq!(launch.branch, None);
    let (launch, _) = answered(Answer::BranchName("fix".into()));
    assert_eq!(launch.branch.as_deref(), Some("fix"));
}

#[test]
fn replacing_the_stopped_agent_makes_the_launch_replace_it() {
    let (launch, _) = answered(Answer::Replace);
    assert!(launch.replace);
}

/// A registered or picked repository keeps the place the launch named it
/// in, so the positional one is not named again with `--repo`.
#[test]
fn a_repository_answer_replaces_the_one_named_positionally() {
    let id: RepositoryId = "repo-1".parse().unwrap();
    let mut positional = Launch {
        target: Some(StartTarget::Repository("../app".into())),
        ..Launch::default()
    };
    Answer::Repository(id.clone()).apply(&mut positional, &mut Dialogue::default());
    let named = StartTarget::Repository(id.to_string());
    assert_eq!(
        (positional.target, positional.repository),
        (Some(named), None)
    );
    let (picked, _) = answered(Answer::Repository(id.clone()));
    assert_eq!(picked.repository, Some(id.to_string()));
}

#[test]
fn a_repository_only_other_machines_have_is_named_by_its_origin() {
    let url = "https://forge.test/team/app.git";
    let (picked, _) = answered(Answer::Origin(url.into()));
    assert_eq!(picked.repository.as_deref(), Some(url));
}

/// A picked space fills the flag that left it open.
#[test]
fn a_picked_space_fills_its_flag() {
    let space: SpaceSelector = "3".parse().unwrap();
    let picked = SpaceChoice::Space(space.clone());
    let (launch, _) = answered(Answer::Space(SpacePurpose::In, space.clone()));
    assert_eq!(launch.in_workspace, Some(picked.clone()));
    let (launch, _) = answered(Answer::Space(SpacePurpose::Copy, space.clone()));
    assert_eq!(launch.copy, Some(picked.clone()));
    let (launch, _) = answered(Answer::Space(SpacePurpose::Fork, space));
    assert_eq!(launch.fork_from, Some(picked));
}
