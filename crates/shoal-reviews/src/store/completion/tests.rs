use super::*;
use crate::reviews::{ReviewState, ReviewTarget};
use crate::stand_in::Fixture;
use crate::store::{self, Commits, StoredPart};
use shoal_protocol::time::UnixTime;
use shoal_store::{
    Write,
    test_support::{seeds, watches::poll_pending},
};

fn request(tx: &Write<'_>, reviewer: &str) -> Result<ReviewId> {
    store::request(
        tx,
        &"workspace".into(),
        &ReviewTarget::Workspace,
        (&reviewer.into(), &"claude".into()),
        Commits {
            head: &"old".into(),
            base: &"base".into(),
        },
        UnixTime::from_seconds(1),
    )
}

fn join(tx: &Write<'_>, id: ReviewId, lead: ReviewId) {
    store::change_record(tx, id, |review| {
        review.part = Some(StoredPart {
            lead,
            position: if id == lead { 1 } else { 2 },
            count: 2,
            subject: "Subject".into(),
            patch_id: "patch".into(),
            series: "old".into(),
            base: "base".into(),
        });
    });
}

async fn cancel(fixture: &Fixture, id: ReviewId) -> Result<()> {
    let records = fixture.records.clone();
    fixture
        .reviews
        .store
        .write(move |tx| {
            store::ensure_moved(store::cancel(
                tx,
                &*records,
                id,
                None,
                UnixTime::from_seconds(2),
            )?)
        })
        .await
}

#[tokio::test]
async fn changing_series_wakes_both_series_and_leaves_another_review_asleep() -> Result<()> {
    let fixture = Fixture::new(tempfile::tempdir()?, "").await;
    let reviews = &fixture.reviews;
    let (a, b, member, other) = reviews
        .store
        .write(|tx| {
            let a = request(tx, "a")?;
            let b = request(tx, "b")?;
            let member = request(tx, "member")?;
            join(tx, a, a);
            join(tx, b, b);
            join(tx, member, a);
            Ok((a, b, member, request(tx, "other")?))
        })
        .await?;
    let wait = |id| reviews.wait(&*fixture.daemon, id);
    let mut first = std::pin::pin!(wait(a));
    let mut second = std::pin::pin!(wait(b));
    let mut unrelated = std::pin::pin!(wait(other));
    let left = poll_pending(first.as_mut());
    let joined = poll_pending(second.as_mut());
    let untouched = poll_pending(unrelated.as_mut());

    reviews
        .store
        .write(move |tx| {
            join(tx, member, b);
            Ok(())
        })
        .await?;
    assert_eq!((left.count(), joined.count(), untouched.count()), (1, 1, 0));
    let records = fixture.records.clone();
    reviews
        .store
        .write(move |tx| {
            let submitted = store::Submitted {
                commits: None,
                summary: Some("Looks good"),
                approve: true,
            };
            store::ensure_moved(store::submit(
                tx,
                &*records,
                a,
                &"workspace".into(),
                &submitted,
                UnixTime::from_seconds(2),
            )?)
        })
        .await?;
    cancel(&fixture, b).await?;
    let review = first.await?;
    assert_eq!(review.state, ReviewState::Finished);
    assert_eq!(review.summary.as_deref(), Some("Looks good"));
    assert_eq!(review.outdated, Some(true));

    let remaining = poll_pending(second.as_mut());
    cancel(&fixture, member).await?;
    assert_eq!((remaining.count(), untouched.count()), (1, 0));
    let review = second.await?;
    assert_eq!((review.id, review.state), (b, ReviewState::Cancelled));
    Ok(())
}

#[tokio::test]
async fn workspace_removal_ends_a_pending_review_wait() -> Result<()> {
    let fixture = Fixture::new(tempfile::tempdir()?, "").await;
    let store = &fixture.reviews.store;
    let id = store.write(|tx| request(tx, "reviewer")).await?;
    let mut wait = std::pin::pin!(fixture.reviews.wait(&*fixture.daemon, id));
    let waiting = poll_pending(wait.as_mut());
    store
        .write(|tx| seeds::forget_space(tx, &"workspace".into()))
        .await?;
    assert_eq!(waiting.count(), 1);
    let error = wait.await.unwrap_err();
    assert!(error.to_string().contains("does not exist"), "{error:#}");
    Ok(())
}
