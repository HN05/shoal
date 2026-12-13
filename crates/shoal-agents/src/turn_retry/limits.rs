use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;

use super::RESET_MARGIN;
use super::store::{self, Recorded, StoredRetry, WaitedKey};
use crate::Agents;
use crate::follow_ups::FollowUps;
use crate::log;
use crate::state::TurnFailure;
use crate::time::UnixTime;
use crate::upstream_limits::standing::{Key, Limits, Route};

/// The limit a turn retry waits to lift: its key and when it lifts at the
/// latest, its named end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waited {
    pub key: WaitedKey,
    pub until: UnixTime,
}

/// The limit a retry of `execution`'s turn, which ended on `failure`, waits
/// for at `now`: that of the key its proxy last met, while it stands, when a
/// limit ended the turn. A proxy that forwards each agent's own login names
/// no key a lift can be told of, so its turns back off as other failures do.
pub fn waited(
    limits: &Limits,
    execution: &ExecutionId,
    failure: TurnFailure,
    now: UnixTime,
) -> Option<Waited> {
    if !ends_on_limit(failure) {
        return None;
    }
    let key = limits.last(execution)?;
    let standing = limits.standing(now).remove(key)?;
    Some(Waited {
        key: WaitedKey::of(key)?,
        until: standing.met.until,
    })
}

/// Whether a turn that ended on `failure` met a limit, whose key its retry
/// may wait for. Any other failure, such as a server error while a limit
/// of another model stands, backs off.
fn ends_on_limit(failure: TurnFailure) -> bool {
    failure == TurnFailure::RateLimited
}

impl WaitedKey {
    /// What a retry waits for to wait for a limit of `key`; none for a key
    /// of an agent's own login, which names no account.
    pub fn of(key: &Key) -> Option<Self> {
        match &key.route {
            Route::Account(account) => Some(Self {
                account: account.clone(),
                model: key.model.clone(),
            }),
            Route::Tool(_) => None,
        }
    }
}

impl StoredRetry {
    /// It waits for `waited` to lift instead of its backoff: until a margin
    /// past the limit's end, or a lift of its key before that.
    pub fn waiting_for(self, waited: Waited) -> Self {
        Self {
            due_at: waited.until + RESET_MARGIN,
            limit: Some(waited.key),
            ..self
        }
    }

    /// It is due at `now`, since its key lifted; a retry due earlier keeps
    /// its time.
    pub(super) fn lifted(self, now: UnixTime) -> Self {
        Self {
            due_at: self.due_at.min(now),
            ..self
        }
    }
}

/// What a limit of `key`, standing until `until`, makes of `recorded`, a
/// pending retry, when it holds it: one that waits for `key`, or the retry
/// of the turn of `execution`, whose proxy met the limit, recorded before
/// the limit and so waiting for no key yet. It then waits for `key`, until
/// past `until` at least.
fn held(
    recorded: &Recorded,
    execution: &ExecutionId,
    key: &WaitedKey,
    until: UnixTime,
) -> Option<StoredRetry> {
    let holds = match &recorded.retry.limit {
        Some(waits) => waits == key,
        None => recorded.execution == *execution && ends_on_limit(recorded.retry.failure),
    };
    holds.then(|| {
        let retry = recorded.retry.clone();
        let due_at = retry.due_at.max(until + RESET_MARGIN);
        StoredRetry {
            due_at,
            limit: Some(key.clone()),
            ..retry
        }
    })
}

/// What the lift of `key` at `now` makes of `recorded`, a pending retry,
/// when it waits for that key.
fn lifted(recorded: &Recorded, key: &WaitedKey, now: UnixTime) -> Option<StoredRetry> {
    (recorded.retry.limit.as_ref() == Some(key)).then(|| recorded.retry.clone().lifted(now))
}

/// Hold the pending retries a limit of `key`, which `execution`'s proxy
/// met, holds until past `until`, as [`held`] decides.
fn hold(
    tx: &Write<'_>,
    execution: &ExecutionId,
    key: &WaitedKey,
    until: UnixTime,
) -> Result<FollowUps> {
    rewrite_pending(tx, |recorded| held(recorded, execution, key, until))
}

/// Make the pending retries that wait for `key` due at `now`, since it
/// lifted.
fn lift(tx: &Write<'_>, key: &WaitedKey, now: UnixTime) -> Result<FollowUps> {
    rewrite_pending(tx, |recorded| lifted(recorded, key, now))
}

/// Keep what `decide` makes of each pending retry, where it changes one,
/// waking their delivery to read the new times.
fn rewrite_pending(
    tx: &Write<'_>,
    decide: impl Fn(&Recorded) -> Option<StoredRetry>,
) -> Result<FollowUps> {
    let mut changed = false;
    for recorded in store::pending(&tx.state(), None) {
        let retry = decide(&recorded).filter(|retry| *retry != recorded.retry);
        if let Some(retry) = retry {
            changed = true;
            store::set(tx, &recorded.space, retry);
        }
    }
    Ok(FollowUps::wake_if(changed, Wake::TurnRetry))
}

impl Agents {
    /// Hold the pending turn retries that a limit of `key`, met by
    /// `execution`'s proxy until `until`, holds. A key of an agent's own
    /// login holds none. Failures only log, since the limit holds the queue
    /// regardless.
    pub(crate) async fn hold_limited_retries(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        key: &Key,
        until: UnixTime,
    ) {
        let Some(key) = WaitedKey::of(key) else {
            return;
        };
        let execution = execution.clone();
        let held = (self.store)
            .write(move |tx| hold(tx, &execution, &key, until))
            .await;
        match held {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("hold the turn retries of an upstream limit: {error:#}"),
        }
    }

    /// Make the pending turn retries that wait for `key` due now, since it
    /// lifted. Failures only log, as the lift's other effects go on.
    pub(crate) async fn lift_limited_retries(&self, daemon: &dyn crate::daemon::Daemon, key: &Key) {
        let Some(key) = WaitedKey::of(key) else {
            return;
        };
        let now = UnixTime::now();
        let lifted = (self.store).write(move |tx| lift(tx, &key, now)).await;
        match lifted {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("retry the turns of a lifted upstream limit: {error:#}"),
        }
    }
}

#[cfg(test)]
mod tests;
