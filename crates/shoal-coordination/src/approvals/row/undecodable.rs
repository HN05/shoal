//! The log of the requests that lists leave out because their records do
//! not decode, which names each at most once an hour.
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use shoal_daemon_base::log;

/// How long a request's log line waits before the next: lists run every few
/// seconds, and a record stays undecodable until someone repairs it.
const AGAIN: Duration = Duration::from_secs(3600);

/// When each request left out was last logged, by its key. It is static
/// because lists run in transactions other crates open, which reach no
/// service.
static LOGGED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);

/// Log that a list leaves out the request stored under `key` for `error`,
/// unless it was logged within [`AGAIN`].
pub(super) fn left_out(key: &str, error: &anyhow::Error) {
    let now = Instant::now();
    let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    if logged
        .get(key)
        .is_some_and(|at| now.duration_since(*at) < AGAIN)
    {
        return;
    }
    logged.insert(key.to_owned(), now);
    log!("approvals: left out of lists: {error:#}");
}
