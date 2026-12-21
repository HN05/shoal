use proptest::prelude::Strategy;
use shoal_forge_types::ci::{check_state::CheckState, commit_status::StatusState};

use super::*;

fn status(state: StatusState, description: &str) -> CommitStatus {
    CommitStatus {
        context: "shoal/review".into(),
        state,
        description: description.into(),
        target_url: None,
    }
}

fn shown(state: CheckState, description: &str) -> CheckResult {
    CheckResult {
        name: "shoal/review".into(),
        result: state,
        description: Some(description.into()),
    }
}

fn ci() -> CheckResult {
    CheckResult {
        name: "ci".into(),
        result: CheckState::Failure,
        description: None,
    }
}

#[test]
fn a_head_without_a_wanted_status_gets_none() {
    let checks = [shown(
        CheckState::Pending,
        "0/1 commit reviewed, review running",
    )];
    assert_eq!(status_to_post(None, &checks), None);
}

#[test]
fn a_status_the_forge_lacks_is_posted() {
    let wanted = status(StatusState::Pending, "0/2 commits reviewed, review running");
    assert_eq!(status_to_post(Some(wanted.clone()), &[ci()]), Some(wanted));
}

#[test]
fn a_status_the_forge_shows_is_posted_again_only_once_it_changes() {
    let open = "2/2 commits reviewed, 2 findings open";
    let checks = [ci(), shown(CheckState::Failure, open)];
    let posted = status(StatusState::Failure, open);
    assert_eq!(status_to_post(Some(posted), &checks), None);
    let settled = status(StatusState::Failure, "2/2 commits reviewed, 1 finding open");
    assert_eq!(
        status_to_post(Some(settled.clone()), &checks),
        Some(settled)
    );
}

#[test]
fn a_status_the_forge_shows_in_another_state_is_posted_again() {
    let reviewed = "2/2 commits reviewed";
    let wanted = status(StatusState::Success, reviewed);
    assert_eq!(
        status_to_post(
            Some(wanted.clone()),
            &[shown(CheckState::Pending, reviewed)]
        ),
        Some(wanted)
    );
}

#[test]
fn a_change_of_link_alone_posts_nothing() {
    let reviewed = "1/1 commit reviewed";
    let wanted = CommitStatus {
        target_url: Some("https://forge.example/team/repo/pulls/1".into()),
        ..status(StatusState::Success, reviewed)
    };
    let checks = [shown(CheckState::Success, reviewed)];
    assert_eq!(status_to_post(Some(wanted), &checks), None);
}

const HEAD: &str = "1111111111111111111111111111111111111111";

fn read(state: SnapshotState) -> anyhow::Result<Snapshot> {
    let read = serde_json::json!({
        "comments": {},
        "checks": {
            "shoal/review": {"name": "shoal/review", "state": "pending", "revision": HEAD},
            "ci": {"name": "ci", "state": "failure", "revision": "0000000"},
        },
        "head": HEAD,
        "errors": {},
    });
    Ok(serde_json::from_value::<Snapshot>(read)?.with_state(Some(state)))
}

#[test]
fn an_open_prs_head_is_polled_with_the_checks_on_it() -> anyhow::Result<()> {
    let pr: ItemRef = "https://forge.example/team/repo/pulls/1".parse()?;
    assert_eq!(
        PolledHead::of(&pr, &read(SnapshotState::Open)?),
        Some(PolledHead {
            pr: pr.clone(),
            head: CommitId::from(HEAD),
            local_branch: None,
            checks: vec![CheckResult {
                name: "shoal/review".into(),
                result: CheckState::Pending,
                description: None,
            }],
        })
    );
    assert_eq!(PolledHead::of(&pr, &read(SnapshotState::Merged)?), None);
    let issue: ItemRef = "https://forge.example/team/repo/issues/2".parse()?;
    assert_eq!(PolledHead::of(&issue, &read(SnapshotState::Open)?), None);
    Ok(())
}

fn wanted() -> impl Strategy<Value = Option<CommitStatus>> {
    let state = proptest::sample::select(StatusState::ALL);
    let description = proptest::sample::select(vec!["1/1 commit reviewed", "0/2 commits reviewed"]);
    proptest::option::of((state, description).prop_map(|(state, text)| status(state, text)))
}

fn shown_checks() -> impl Strategy<Value = Vec<CheckResult>> {
    let name = proptest::sample::select(vec!["shoal/review", "ci"]);
    let state = proptest::sample::select(CheckState::ALL);
    let description = proptest::option::of(proptest::sample::select(vec![
        "1/1 commit reviewed",
        "0/2 commits reviewed",
    ]));
    let check = (name, state, description).prop_map(|(name, result, description)| CheckResult {
        name: name.into(),
        result,
        description: description.map(str::to_owned),
    });
    proptest::collection::vec(check, 0..3)
}

fn check_showing(state: StatusState) -> CheckState {
    match state {
        StatusState::Pending => CheckState::Pending,
        StatusState::Success => CheckState::Success,
        StatusState::Failure => CheckState::Failure,
    }
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_posted_status_settles_once_the_forge_shows_it(
        wanted in wanted(),
        checks in shown_checks(),
    ) {
        let post = status_to_post(wanted.clone(), &checks);
        proptest::prop_assert!(post.is_none() || post == wanted);
        if let Some(post) = post {
            let mut shown: Vec<_> = (checks.iter())
                .filter(|check| check.name != post.context)
                .cloned()
                .collect();
            shown.push(CheckResult {
                name: post.context.clone(),
                result: check_showing(post.state),
                description: Some(post.description.clone()),
            });
            proptest::prop_assert_eq!(status_to_post(Some(post), &shown), None);
        }
    }
}
