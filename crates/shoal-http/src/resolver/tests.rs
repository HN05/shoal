use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

const ADDRESS: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 7));

/// A lookup that counts its calls, takes a second to answer, and answers
/// with [`ADDRESS`] until it is told to fail.
#[derive(Default)]
struct Counted {
    calls: AtomicUsize,
    failing: AtomicBool,
}

impl Counted {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn fail(&self) {
        self.failing.store(true, Ordering::SeqCst);
    }
}

impl Lookup for Arc<Counted> {
    fn lookup(&self, _host: String) -> BoxFuture<'static, io::Result<Vec<IpAddr>>> {
        let counted = self.clone();
        Box::pin(async move {
            counted.calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(1)).await;
            if counted.failing.load(Ordering::SeqCst) {
                Err(io::Error::other("REFUSED"))
            } else {
                Ok(vec![ADDRESS])
            }
        })
    }
}

fn resolver() -> (Arc<Counted>, Resolver) {
    let counted = Arc::new(Counted::default());
    (counted.clone(), Resolver::new(Arc::new(counted)))
}

async fn advance(by: Duration) {
    tokio::time::advance(by).await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_stands_for_five_minutes_whatever_its_ttl() {
    let (counted, resolver) = resolver();
    assert_eq!(resolver.resolve("forge.test").await.unwrap(), [ADDRESS]);
    advance(Duration::from_secs(4 * 60)).await;
    assert_eq!(resolver.resolve("FORGE.test").await.unwrap(), [ADDRESS]);
    assert_eq!(counted.calls(), 1);
    advance(Duration::from_secs(60)).await;
    resolver.resolve("forge.test").await.unwrap();
    assert_eq!(counted.calls(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_failed_lookup_keeps_the_last_answer_for_an_hour() {
    let (counted, resolver) = resolver();
    resolver.resolve("forge.test").await.unwrap();
    counted.fail();
    advance(Duration::from_secs(50 * 60)).await;
    assert_eq!(resolver.resolve("forge.test").await.unwrap(), [ADDRESS]);
    advance(Duration::from_secs(10 * 60)).await;
    let failed = resolver.resolve("forge.test").await.unwrap_err();
    assert!(
        failed.to_string().contains("REFUSED"),
        "{failed} does not name the lookup's failure"
    );
    assert_eq!(counted.calls(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_expired_answer_is_looked_up_again() {
    let (counted, resolver) = resolver();
    resolver.resolve("forge.test").await.unwrap();
    resolver.expire("forge.test");
    resolver.resolve("forge.test").await.unwrap();
    assert_eq!(counted.calls(), 2);
    resolver.resolve("forge.test").await.unwrap();
    assert_eq!(counted.calls(), 2);
}

#[tokio::test(start_paused = true)]
async fn concurrent_callers_share_one_lookup() {
    let (counted, resolver) = resolver();
    let resolves = (0..5).map(|_| resolver.resolve("forge.test"));
    let answers = futures_util::future::join_all(resolves).await;
    assert!(answers.iter().all(|answer| answer.is_ok()));
    assert_eq!(counted.calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn concurrent_callers_share_one_failed_lookup() {
    let (counted, resolver) = resolver();
    counted.fail();
    let resolves = (0..5).map(|_| resolver.resolve("forge.test"));
    let answers = futures_util::future::join_all(resolves).await;
    assert!(answers.iter().all(|answer| answer.is_err()));
    assert_eq!(counted.calls(), 1);
}
