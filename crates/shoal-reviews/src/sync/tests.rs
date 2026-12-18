use shoal_protocol::threads::Outcome;

use super::*;
use crate::daemon::{ForgeThreads, Threads as _};
use crate::forge::{
    activity::view::{Review as ForgeReview, SubmittedReviewState},
    numbers::CommentId,
};
use crate::stand_in::{
    Fixture,
    reviewed::{PULL, reviewed_fixture},
};

const AGENT: &str = "shoal-bot";

/// The forge thread the agent account started with `posted`, the first
/// line comment of a published review, with `replies`, each its ID,
/// author and text, resolved by `resolver`.
fn forge_threads(
    posted: &LineComment,
    replies: &[(u64, &str, &str)],
    resolver: Option<&str>,
) -> ForgeThreads {
    let comment = |id: u64, author: &str, body: &str| ReviewComment {
        id: CommentId::new(id),
        post: None,
        thread: CommentId::new(10),
        author: author.into(),
        created_at: String::new(),
        path: posted.path.clone(),
        line: Some(posted.line),
        body: body.into(),
        resolved: Some(resolver.is_some()),
        resolver: resolver.map(str::to_owned),
        reactions: Vec::new(),
    };
    let first = comment(10, AGENT, &posted.body);
    let comments = std::iter::once(first)
        .chain(
            replies
                .iter()
                .map(|(id, author, body)| comment(*id, author, body)),
        )
        .collect();
    ForgeThreads {
        reviews: vec![ForgeReview {
            author: AGENT.into(),
            state: SubmittedReviewState::Commented,
            submitted_at: String::new(),
            commit: None,
            body: String::new(),
            comments,
        }],
        agent: AGENT.into(),
        user: None,
        resolves: true,
    }
}

impl Fixture {
    /// A review published with sync, whose finding's line comment the
    /// forge holds; the comment.
    async fn published_with_sync(&self) -> LineComment {
        let (id, _) = self.reviewed(false, "one\ntwo\nthree\n").await;
        self.submit_reviewed(id).await;
        // The forge holds the line comment once the review is posted.
        let posted = {
            let review = self.reviews.stored(id).await.unwrap();
            let thread = review.threads[0].clone();
            let at = thread.about().unwrap().original.clone();
            LineComment {
                path: at.path,
                line: 2,
                side: crate::forge::items::review::Side::New,
                body: crate::publish::render(&thread, false),
            }
        };
        *self.recorded.forge_threads.lock().unwrap() = forge_threads(&posted, &[], None);
        self.reviews.publish(&*self.daemon, id, true).await.unwrap();
        posted
    }

    /// A sync pass that reads the forge, however recently one did.
    async fn sync(&self) {
        self.reviews.forge_reads.lock().unwrap().clear();
        let pull: ItemRef = PULL.parse().unwrap();
        let owner = &self.workspace.id;
        self.reviews
            .sync_pull(&*self.daemon, owner, &pull)
            .await
            .unwrap();
    }

    fn finding(&self) -> Thread {
        self.records.threads.lock().unwrap()[0].clone()
    }
}

#[tokio::test]
async fn a_forge_reply_lands_in_its_finding_once() {
    let fixture = reviewed_fixture().await;
    let posted = fixture.published_with_sync().await;
    let replies = [
        (11, "ann", "Is this still needed?"),
        (12, AGENT, "**Shoal**: echo"),
    ];
    *fixture.recorded.forge_threads.lock().unwrap() = forge_threads(&posted, &replies, None);
    fixture.sync().await;
    fixture.sync().await;
    let finding = fixture.finding();
    let texts: Vec<&str> = finding
        .posts
        .iter()
        .map(|post| post.post.text.as_str())
        .collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[1].contains("Is this still needed?"), "{texts:?}");
    assert!(texts[1].starts_with("**ann** on the forge"), "{texts:?}");
    assert!(fixture.recorded.thread_changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_post_in_the_finding_replies_in_its_forge_thread() {
    let fixture = reviewed_fixture().await;
    fixture.published_with_sync().await;
    let finding = fixture.finding();
    fixture
        .recorded
        .post_for_user(&finding, "Only on empty input?".into())
        .await
        .unwrap();
    fixture.sync().await;
    fixture.sync().await;
    let changes = fixture.recorded.thread_changes.lock().unwrap().clone();
    let replies: Vec<Option<&str>> = changes
        .iter()
        .map(|change| change.reply.as_deref())
        .collect();
    assert_eq!(replies, [Some("**the user**: Only on empty input?")]);
    assert_eq!(changes[0].thread, ThreadTarget::Comment(CommentId::new(10)));
}

#[tokio::test]
async fn a_resolve_on_the_forge_dismisses_the_finding_naming_who() {
    let fixture = reviewed_fixture().await;
    let posted = fixture.published_with_sync().await;
    *fixture.recorded.forge_threads.lock().unwrap() = forge_threads(&posted, &[], Some("ann"));
    fixture.sync().await;
    let outcome = fixture
        .finding()
        .resolution
        .map(|resolution| resolution.outcome);
    let login = "ann".to_owned();
    assert_eq!(outcome, Some(Outcome::Dismissed { login }));
}

#[tokio::test]
async fn a_reply_the_forge_refused_goes_on_the_next_pass() {
    let fixture = reviewed_fixture().await;
    fixture.published_with_sync().await;
    let finding = fixture.finding();
    (fixture.recorded)
        .post_for_user(&finding, "Only on empty input?".into())
        .await
        .unwrap();
    *fixture.recorded.thread_change_failures.lock().unwrap() = 1;
    fixture.sync().await;
    assert!(fixture.recorded.thread_changes.lock().unwrap().is_empty());
    fixture.sync().await;
    assert_eq!(fixture.recorded.thread_changes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_forge_reopen_reopens_the_finding_before_its_reply_lands() {
    let fixture = reviewed_fixture().await;
    let posted = fixture.published_with_sync().await;
    let number = fixture.finding().number;
    let fixed = Some(Outcome::Fixed);
    fixture.records.resolve(number, fixed);
    *fixture.recorded.forge_threads.lock().unwrap() = forge_threads(&posted, &[], Some(AGENT));
    fixture.sync().await;
    let reply = [(11, "ann", "This came back.")];
    *fixture.recorded.forge_threads.lock().unwrap() = forge_threads(&posted, &reply, None);
    fixture.sync().await;
    let finding = fixture.finding();
    assert!(finding.is_open(), "{:?}", finding.resolution);
    let last = finding.posts.last().map(|post| post.post.text.clone());
    let last = last.unwrap_or_default();
    assert!(last.contains("This came back."), "{last}");
}

#[tokio::test]
async fn a_read_of_the_forge_names_what_the_sync_delivers_of_the_pr() {
    let fixture = reviewed_fixture().await;
    let pull: ItemRef = PULL.parse().unwrap();
    let owner = &fixture.workspace.id;
    assert_eq!(fixture.reviews.synced_activity(owner, &pull), None);
    fixture.published_with_sync().await;
    fixture.sync().await;
    let synced = fixture.reviews.synced_activity(owner, &pull).unwrap();
    assert_eq!(synced.agent, AGENT);
    assert_eq!(synced.linked, [CommentId::new(10)].into());
}

#[test]
fn news_reads_the_forge_at_once_only_while_the_last_read_did_not_try_it() {
    let now = std::time::Instant::now();
    let stuck = News::from([(4, None)]);
    let last = ForgeRead {
        at: now,
        news: stuck.clone(),
    };
    assert!(read_due(&stuck, None, now));
    assert!(!read_due(&stuck, Some(&last), now));
    assert!(!read_due(&News::new(), Some(&last), now));
    let posted = News::from([(4, None), (6, Some(3))]);
    assert!(read_due(&posted, Some(&last), now));
    assert!(read_due(&stuck, Some(&last), now + FORGE_READS));
}
