use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use super::*;

/// A token that counts how often it is fetched.
struct Counted {
    token: &'static str,
    fetches: Arc<AtomicUsize>,
}

impl Token for Counted {
    fn fetch(&self) -> BoxFuture<'_, Result<String>> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(self.token.to_owned()) })
    }
}

fn logins(host: &str, token: &'static str, fetches: &Arc<AtomicUsize>) -> Logins {
    let mut logins = Logins::default();
    let token = Box::new(Counted {
        token,
        fetches: fetches.clone(),
    });
    logins.insert(host, Login { token, email: None });
    logins
}

#[tokio::test]
async fn tokens_are_fetched_once_for_a_host_in_any_case() {
    let fetches = Arc::new(AtomicUsize::new(0));
    let logins = logins("Forge.Example", "abc", &fetches);
    assert_eq!(logins.token("forge.example").await.unwrap(), Some("abc"));
    assert_eq!(logins.token("FORGE.example").await.unwrap(), Some("abc"));
    assert_eq!(logins.token("other.example").await.unwrap(), None);
    assert_eq!(fetches.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn malformed_tokens_are_refused() {
    let fetches = Arc::new(AtomicUsize::new(0));
    for token in ["", " ", "a b", "a\"b", "a\\b", "a\nb"] {
        let logins = logins("forge.example", token, &fetches);
        assert!(logins.token("forge.example").await.is_err(), "{token:?}");
    }
    let padded = logins("forge.example", " abc\n", &fetches);
    assert_eq!(padded.token("forge.example").await.unwrap(), Some("abc"));
}

#[tokio::test]
async fn git_logins_take_the_forges_username() {
    let fetches = Arc::new(AtomicUsize::new(0));
    let logins = logins("forge.example", "abc", &fetches);
    let signer = logins.get("forge.example").unwrap();
    let login = signer.git_login(ForgeKind::Forgejo).await.unwrap();
    assert_eq!((login.username, login.password.as_str()), ("token", "abc"));
}
