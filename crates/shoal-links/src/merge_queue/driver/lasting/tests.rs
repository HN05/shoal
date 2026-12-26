use std::time::{Duration, Instant};

use shoal_daemon_base::conditions::Condition;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Store;
use tempfile::TempDir;

use super::{Kind, Lasting, Met, Trouble};
use crate::merge_queue::rank::GRACE;

impl Kind for &'static str {
    fn cause(&self) -> String {
        (*self).to_owned()
    }
}

fn trouble(kinds: &[&'static str]) -> Trouble<&'static str> {
    Trouble {
        kinds: kinds.to_vec(),
        message: kinds.join(", "),
    }
}

/// A round that completed and met `kinds`, none for a clean one.
fn completed(kinds: &[&'static str]) -> Met<&'static str> {
    Met::All((!kinds.is_empty()).then(|| trouble(kinds)))
}

/// A round that failed, which tells nothing of the PRs.
fn failed() -> Met<&'static str> {
    Met::Only(trouble(&["round"]))
}

/// A daemon's rounds of one repository's queue, which tell the user what
/// is news.
struct Rounds {
    lasting: Lasting<&'static str>,
    store: Store,
    repository: RepositoryId,
    _dir: TempDir,
}

impl Rounds {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let schemas = crate::migrations::TESTED;
        let store = (shoal_store::test_support::unsynced_store_with(path, schemas))
            .await
            .unwrap();
        Self {
            lasting: Lasting::new(Condition::MergeQueueFailing),
            store,
            repository: RepositoryId::from("r1"),
            _dir: dir,
        }
    }

    /// What the user hears of a round that `met` trouble at `at`.
    async fn news(&self, met: Met<&'static str>, at: Instant) -> Option<String> {
        let news = (self.lasting.news(&self.store, &self.repository, met, at))
            .await
            .unwrap()?;
        news.heard.record(&self.store).await.unwrap();
        Some(news.message)
    }

    /// The daemon starts again, keeping its store.
    fn restart(&mut self) {
        self.lasting = Lasting::new(Condition::MergeQueueFailing);
    }
}

#[tokio::test]
async fn the_user_hears_once_of_a_trouble_that_lasts_a_grace_period() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    let news = |at| rounds.news(completed(&["pr12"]), at);

    assert_eq!(news(start).await, None);
    assert_eq!(news(start + GRACE - Duration::from_secs(1)).await, None);
    assert_eq!(news(start + GRACE).await.as_deref(), Some("pr12"));
    assert_eq!(news(start + GRACE * 2).await, None);
}

#[tokio::test]
async fn a_restart_repeats_nothing_the_user_heard() {
    let mut rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    rounds.restart();
    let later = start + GRACE * 2;
    assert_eq!(rounds.news(completed(&["pr12"]), later).await, None);
    assert_eq!(rounds.news(completed(&["pr12"]), later + GRACE).await, None);
}

#[tokio::test]
async fn a_trouble_that_ends_while_the_daemon_is_down_is_news_when_it_returns() {
    let mut rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    rounds.restart();
    let later = start + GRACE * 2;
    assert_eq!(rounds.news(completed(&[]), later).await, None);
    rounds.news(completed(&["pr12"]), later).await;
    let told = rounds.news(completed(&["pr12"]), later + GRACE).await;
    assert_eq!(told.as_deref(), Some("pr12"));
}

#[tokio::test]
async fn a_standby_tells_nothing_and_tells_at_once_when_it_takes_over() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    let note = |at| {
        let met = completed(&["pr12"]);
        rounds
            .lasting
            .note(&rounds.store, &rounds.repository, met, at)
    };
    note(start).await.unwrap();
    note(start + GRACE * 2).await.unwrap();

    let driving = start + GRACE * 2 + Duration::from_secs(30);
    let told = rounds.news(completed(&["pr12"]), driving).await;
    assert_eq!(told.as_deref(), Some("pr12"));
}

#[tokio::test]
async fn a_new_kind_of_trouble_is_news_once_it_lasts_a_grace_period_of_its_own() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    let worse = start + GRACE * 2;
    let both = &["pr12", "pr14"];
    assert_eq!(rounds.news(completed(both), worse).await, None);
    let told = rounds.news(completed(both), worse + GRACE).await;
    assert_eq!(told.as_deref(), Some("pr12, pr14"));
}

#[tokio::test]
async fn a_round_that_fails_now_and_then_beside_an_unread_pr_is_no_news() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(failed(), start).await;
    let mut at = start;
    while at < start + GRACE * 12 {
        at += Duration::from_secs(30);
        rounds.news(completed(&["pr12"]), at).await;
    }

    assert_eq!(rounds.news(failed(), at).await, None);
    let next = at + Duration::from_secs(30);
    assert_eq!(rounds.news(completed(&["pr12"]), next).await, None);
}

#[tokio::test]
async fn rounds_that_fail_again_after_they_recovered_are_news_again() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(failed(), start).await;
    assert!(rounds.news(failed(), start + GRACE).await.is_some());
    rounds.news(completed(&["pr12"]), start + GRACE * 2).await;

    let revoked = start + GRACE * 100;
    assert_eq!(rounds.news(failed(), revoked).await, None);
    let told = rounds.news(failed(), revoked + GRACE).await;
    assert_eq!(told.as_deref(), Some("round"));
}

#[tokio::test]
async fn a_clean_round_makes_a_later_trouble_news() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    assert_eq!(rounds.news(completed(&[]), start + GRACE * 2).await, None);
    let again = start + GRACE * 3;
    assert_eq!(rounds.news(completed(&["pr12"]), again).await, None);
    assert!(
        rounds
            .news(completed(&["pr12"]), again + GRACE)
            .await
            .is_some()
    );
}

#[tokio::test]
async fn a_round_that_tells_nothing_ends_no_trouble() {
    let rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    assert_eq!(rounds.news(Met::Unknown, start + GRACE * 2).await, None);
    let later = start + GRACE * 4;
    assert_eq!(rounds.news(completed(&["pr12"]), later).await, None);
}

#[tokio::test]
async fn another_repository_s_trouble_neither_ends_nor_repeats_this_one() {
    let mut rounds = Rounds::new().await;
    let start = Instant::now();
    rounds.news(completed(&["pr12"]), start).await;
    assert!(
        rounds
            .news(completed(&["pr12"]), start + GRACE)
            .await
            .is_some()
    );

    let r1 = std::mem::replace(&mut rounds.repository, RepositoryId::from("r10"));
    assert_eq!(rounds.news(completed(&[]), start + GRACE).await, None);
    rounds.repository = r1;
    assert_eq!(
        rounds.news(completed(&["pr12"]), start + GRACE * 2).await,
        None
    );
}
