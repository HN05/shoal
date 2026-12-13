use proptest::prelude::Strategy;
use shoal_forge_types::ci::commit_status::StatusState;

use super::*;

fn status(state: StatusState, description: &str) -> CommitStatus {
    CommitStatus {
        context: "shoal/review".into(),
        state,
        description: description.into(),
        target_url: None,
    }
}

fn checks(state: CheckState) -> Vec<(String, CheckState)> {
    vec![
        ("ci".into(), CheckState::Failure),
        ("shoal/review".into(), state),
    ]
}

#[test]
fn a_head_without_a_wanted_status_gets_none() {
    let posted = status(StatusState::Pending, "0/1 commit reviewed, review running");
    assert_eq!(
        status_to_post(None, &checks(CheckState::Pending), Some(&posted)),
        None
    );
}

#[test]
fn a_status_not_posted_yet_is_posted() {
    let wanted = status(StatusState::Pending, "0/2 commits reviewed, review running");
    assert_eq!(
        status_to_post(Some(wanted.clone()), &[], None),
        Some(wanted)
    );
}

#[test]
fn a_posted_status_is_posted_again_only_once_it_changes() {
    let posted = status(
        StatusState::Failure,
        "2/2 commits reviewed, 2 findings open",
    );
    let shown = checks(CheckState::Failure);
    assert_eq!(
        status_to_post(Some(posted.clone()), &shown, Some(&posted)),
        None
    );
    // The forge has yet to list a status just posted.
    assert_eq!(
        status_to_post(Some(posted.clone()), &[], Some(&posted)),
        None
    );
    let settled = status(StatusState::Failure, "2/2 commits reviewed, 1 finding open");
    assert_eq!(
        status_to_post(Some(settled.clone()), &shown, Some(&posted)),
        Some(settled)
    );
}

#[test]
fn a_status_the_forge_shows_in_another_state_is_posted_again() {
    let wanted = status(StatusState::Success, "2/2 commits reviewed");
    assert_eq!(
        status_to_post(
            Some(wanted.clone()),
            &checks(CheckState::Pending),
            Some(&wanted)
        ),
        Some(wanted.clone())
    );
    // Another check's state is no status of this one's.
    let other = vec![("ci".into(), CheckState::Failure)];
    assert_eq!(
        status_to_post(Some(wanted.clone()), &other, Some(&wanted)),
        None
    );
}

/// The commit `commit` of the repository `path` on a Forgejo host.
fn on(path: &str, commit: &str) -> anyhow::Result<PostedOn> {
    let forge = ForgeRepo::parse(&format!("https://forge.example/{path}.git"))?;
    Ok(PostedOn::new(&forge, &CommitId::from(commit)))
}

#[test]
fn recorded_statuses_keep_the_latest_of_each_context_of_the_most_recent_commits()
-> anyhow::Result<()> {
    let recorded = CommitStatuses::default();
    let first = on("team/repo", "first")?;
    recorded.record(first.clone(), status(StatusState::Pending, "running"));
    recorded.record(first.clone(), status(StatusState::Success, "reviewed"));
    let attested = CommitStatus {
        context: "shoal/attest/test".into(),
        ..status(StatusState::Success, "shoal run test passed")
    };
    recorded.record(first.clone(), attested.clone());
    assert_eq!(
        recorded
            .of(&first, "shoal/review")
            .map(|status| status.state),
        Some(StatusState::Success)
    );
    assert_eq!(recorded.all_of(&first).len(), 2);
    assert_eq!(recorded.of(&first, "shoal/attest/test"), Some(attested));
    for commit in 0..REMEMBERED_STATUSES {
        let commit = on("team/repo", &commit.to_string())?;
        recorded.record(commit, status(StatusState::Success, "reviewed"));
    }
    assert_eq!(recorded.all_of(&first), []);
    assert!(
        recorded
            .of(&on("team/repo", "0")?, "shoal/review")
            .is_some()
    );
    Ok(())
}

#[test]
fn a_status_posted_in_one_repository_leaves_another_with_the_commit_to_post() -> anyhow::Result<()>
{
    let posted = CommitStatuses::default();
    let wanted = status(StatusState::Success, "1/1 commit reviewed");
    posted.record(on("team/repo", "shared")?, wanted.clone());
    let fork = posted.of(&on("other/repo", "shared")?, "shoal/review");
    assert_eq!(fork, None);
    assert_eq!(
        status_to_post(Some(wanted.clone()), &[], fork.as_ref()),
        Some(wanted)
    );
    Ok(())
}

const HEAD: &str = "1111111111111111111111111111111111111111";

/// A read of a PR in `state` at [`HEAD`], with a check on it and one kept
/// from an earlier head.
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
            checks: vec![("shoal/review".into(), CheckState::Pending)],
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

fn shown() -> impl Strategy<Value = Vec<(String, CheckState)>> {
    let name = proptest::sample::select(vec!["shoal/review", "ci"]);
    let state = proptest::sample::select(CheckState::ALL);
    proptest::collection::vec((name.prop_map(str::to_owned), state), 0..3)
}

/// A check state the forge reports a status in `state` as.
fn check_showing(state: StatusState) -> CheckState {
    match state {
        StatusState::Pending => CheckState::Pending,
        StatusState::Success => CheckState::Success,
        StatusState::Failure => CheckState::Failure,
    }
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Whatever the forge shows and was posted, only the wanted status is
    /// ever posted, and once it is and the forge shows it, nothing more.
    #[test]
    fn a_posted_status_settles_once_the_forge_shows_it(
        wanted in wanted(),
        checks in shown(),
        posted in wanted(),
    ) {
        let post = status_to_post(wanted.clone(), &checks, posted.as_ref());
        proptest::prop_assert!(post.is_none() || post == wanted);
        if let Some(post) = post {
            let mut shown: Vec<_> = (checks.iter())
                .filter(|(name, _)| *name != post.context)
                .cloned()
                .collect();
            shown.push((post.context.clone(), check_showing(post.state)));
            proptest::prop_assert_eq!(status_to_post(Some(post.clone()), &shown, Some(&post)), None);
        }
    }
}
