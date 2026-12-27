use super::*;
use crate::stand_in::Fixture;

const STALLED: Stalled = Stalled {
    turn: 3,
    asleep: false,
};

async fn fixture() -> Fixture {
    Fixture::new(tempfile::tempdir().unwrap(), "").await
}

impl Fixture {
    async fn reviewer_asked(&self) -> ReviewId {
        self.asked("reviewer").await
    }

    async fn asked(&self, reviewer: &'static str) -> ReviewId {
        let workspace = self.workspace.id.clone();
        (self.reviews.store)
            .write(move |tx| {
                let commits = store::Commits {
                    head: &"a1b2c3d".into(),
                    base: &"f0e1d2c".into(),
                };
                let asked = (&reviewer.into(), &"claude".into());
                let target = ReviewTarget::Workspace;
                store::request(tx, &workspace, &target, asked, commits, UnixTime::now())
            })
            .await
            .unwrap()
    }

    async fn sweep(&self, stalled: Option<Stalled>, after: Duration) -> Vec<String> {
        *self.recorded.stalled.lock().unwrap() = stalled;
        let now = UnixTime::now() + after;
        self.reviews
            .report_stalled_reviews(&*self.daemon, now)
            .await;
        std::mem::take(&mut *self.recorded.messages.lock().unwrap())
    }
}

const LATER: Duration = Duration::from_secs(11 * 60);

#[tokio::test]
async fn a_stalled_review_is_reported_once_per_turn_of_its_reviewer() {
    let fixture = fixture().await;
    fixture.reviewer_asked().await;
    assert!(fixture.sweep(None, LATER).await.is_empty());
    let told = fixture.sweep(Some(STALLED), LATER).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("shoal restart reviewer "), "{told:?}");
    assert!(fixture.sweep(Some(STALLED), LATER).await.is_empty());
    let next = Stalled { turn: 4, ..STALLED };
    assert_eq!(fixture.sweep(Some(next), LATER).await.len(), 1);
}

/// The reviewer may have been idle long before the request woke it.
#[tokio::test]
async fn a_review_just_requested_is_not_reported() {
    let fixture = fixture().await;
    fixture.reviewer_asked().await;
    let told = fixture.sweep(Some(STALLED), Duration::ZERO).await;
    assert!(told.is_empty(), "{told:?}");
}

#[tokio::test]
async fn a_review_that_ended_is_not_reported() {
    let fixture = fixture().await;
    let id = fixture.reviewer_asked().await;
    fixture.reviews.drop_request(id).await.unwrap();
    assert!(fixture.sweep(Some(STALLED), LATER).await.is_empty());
}

#[tokio::test]
async fn an_asleep_reviewer_is_reported_with_its_resume() {
    let fixture = fixture().await;
    let id = fixture.reviewer_asked().await;
    let review = fixture.reviews.stored(id).await.unwrap();
    let reviewer = ThreadSpace {
        number: Some(shoal_ids::space_ids::SpaceNumber::new(9)),
        ..ThreadSpace::here("reviewer".into())
    };
    let asleep = Stalled {
        asleep: true,
        ..STALLED
    };
    let told = message(&review, &reviewer, asleep, false);
    assert!(
        told.contains("asleep") && told.contains("shoal resume s9 "),
        "{told}"
    );
}

#[tokio::test]
async fn a_reviewer_its_request_never_reached_is_reported_with_a_new_request() {
    let fixture = fixture().await;
    let id = fixture.reviewer_asked().await;
    (fixture.reviews.store)
        .write(move |tx| {
            store::set_untold(tx, id, true);
            Ok(())
        })
        .await
        .unwrap();
    for asleep in [true, false] {
        let stalled = Stalled {
            turn: i64::from(asleep),
            asleep,
        };
        let told = fixture.sweep(Some(stalled), LATER).await;
        assert!(told[0].contains("Run shoal review request to "), "{told:?}");
    }
}

/// The user may read it away from the PR's workspace.
#[test]
fn a_new_request_of_a_prs_review_names_the_pr() {
    let url = "https://git.example.com/owner/repo/pulls/14";
    let target = ReviewTarget::Pr {
        url: url.parse().unwrap(),
        head: "fix-login".into(),
        base: "main".into(),
        publish: false,
    };
    assert_eq!(
        request_command(&target),
        format!("shoal review request --pr {url}")
    );
}

/// A top-level reviewer is itself the workspace its review names.
#[tokio::test]
async fn a_review_the_user_holds_is_reported_to_the_user() {
    let fixture = fixture().await;
    fixture.asked("workspace").await;
    let messages = fixture.sweep(Some(STALLED), LATER).await;
    assert!(messages.is_empty(), "{messages:?}");
    let notices = fixture.recorded.notices.lock().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
}
