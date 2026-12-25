use shoal_core::test_support::stalls::guard;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use shoal_protocol::forge::items::{item::ItemState, link::ItemKind};

const ORIGIN: &str = "https://github.com/team/repo.git";

/// A feed that counts the feeds running, and reads one issue each time it
/// starts.
#[derive(Default)]
struct Counting {
    started: AtomicUsize,
    running: Arc<AtomicUsize>,
}

/// Counts a feed off once it is dropped.
struct Running(Arc<AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Feed for Counting {
    fn feed(self: Arc<Self>, _origin: String, sink: Sink) -> BoxFuture<'static, ()> {
        let number = self.started.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        self.running.fetch_add(1, Ordering::SeqCst);
        let running = Running(self.running.clone());
        Box::pin(async move {
            let _running = running;
            sink.read(vec![issue(number)], UnixTime::from_seconds(number as i64));
            std::future::pending::<()>().await;
        })
    }
}

fn issue(number: u64) -> Item {
    Item {
        kind: ItemKind::Issue,
        number,
        url: format!("https://github.com/team/repo/issues/{number}")
            .parse()
            .unwrap(),
        title: format!("Issue {number}"),
        state: ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: None,
    }
}

#[tokio::test]
async fn followers_of_one_origin_share_one_feed() {
    let lists = Arc::new(OpenItemLists::default());
    let feed = Arc::new(Counting::default());
    let mut first = lists.follow(ORIGIN, feed.clone());
    // The same origin, as another machine's remote spells it.
    let second = lists.follow("git@github.com:team/repo.git", feed.clone());
    guard("the followed items' change", first.changed())
        .await
        .unwrap();
    assert_eq!(feed.started.load(Ordering::SeqCst), 1);
    assert_eq!(second.current().items, vec![issue(1)]);
}

#[tokio::test]
async fn the_feed_stops_once_the_last_follower_goes() {
    let lists = Arc::new(OpenItemLists::default());
    let feed = Arc::new(Counting::default());
    let mut first = lists.follow(ORIGIN, feed.clone());
    let second = lists.follow(ORIGIN, feed.clone());
    guard("the followed items' change", first.changed())
        .await
        .unwrap();
    drop(first);
    tokio::task::yield_now().await;
    assert_eq!(feed.running.load(Ordering::SeqCst), 1);
    drop(second);
    while feed.running.load(Ordering::SeqCst) > 0 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_new_follower_sees_the_last_read_and_starts_a_feed_again() {
    let lists = Arc::new(OpenItemLists::default());
    let feed = Arc::new(Counting::default());
    let mut first = lists.follow(ORIGIN, feed.clone());
    guard("the followed items' change", first.changed())
        .await
        .unwrap();
    drop(first);
    let mut again = lists.follow(ORIGIN, feed.clone());
    assert_eq!(again.current().items, vec![issue(1)]);
    assert_eq!(again.current().read_at, Some(UnixTime::from_seconds(1)));
    guard("the followed items' change", again.changed())
        .await
        .unwrap();
    assert_eq!(feed.started.load(Ordering::SeqCst), 2);
    assert_eq!(again.current().items, vec![issue(2)]);
}

#[tokio::test]
async fn a_failed_read_keeps_the_last_items() {
    let lists = Arc::new(OpenItemLists::default());
    let feed = Arc::new(Counting::default());
    let mut following = lists.follow(ORIGIN, feed.clone());
    guard("the followed items' change", following.changed())
        .await
        .unwrap();
    let sink = Sink(
        lists.lists.lock().unwrap()[&OriginKey::of(ORIGIN)]
            .items
            .clone(),
    );
    sink.failed("no user_token for github.com".into());
    guard("the followed items' change", following.changed())
        .await
        .unwrap();
    let current = following.current();
    assert_eq!(current.items, vec![issue(1)]);
    assert_eq!(
        current.error.as_deref(),
        Some("no user_token for github.com")
    );
}
