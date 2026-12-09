//! The upstream limits proxies reported, by the execution whose proxy met
//! each and the key it belongs to, with the key each execution last met,
//! the account each tool's proxy sends, and when each key was last tried.
use std::collections::HashMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{
    LimitKey, ServiceLimit, UpstreamAccount, UpstreamApi, UpstreamLimit,
};
use shoal_protocol::hub::upstream_limits::{LimitsReport, ReportedLift};

use super::sharing::{Shared, Taken, merge::Merged};
use crate::time::UnixTime;

/// Where the requests a limit refused went.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Route {
    /// To a proxy's upstream, with its own key, which names the account.
    Account(UpstreamAccount),
    /// With each agent's own login, which the daemon cannot tell apart, so
    /// the tool that sent them stands for it on this machine.
    Tool(Agent),
}

/// What a limit belongs to: where its requests went and the model they
/// named.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub route: Route,
    pub model: Option<String>,
}

impl Key {
    /// The key a proxy reported as `key`, for the proxy of an agent of
    /// `tool`; none for one that sent its agent's own login, of no known
    /// tool.
    pub fn of(key: LimitKey, tool: Option<Agent>) -> Option<Self> {
        let route = match key.account {
            Some(account) => Route::Account(account),
            None => Route::Tool(tool?),
        };
        Some(Self {
            route,
            model: key.model,
        })
    }

    /// The key a proxy that sends its own key reports for it; none for one
    /// that sends each agent's own login, whose reports name no account.
    pub fn limit_key(&self) -> Option<LimitKey> {
        match &self.route {
            Route::Account(account) => Some(LimitKey {
                account: Some(account.clone()),
                model: self.model.clone(),
            }),
            Route::Tool(_) => None,
        }
    }

    /// The upstream its requests went to, when its proxy names one.
    pub fn upstream(&self) -> Option<&str> {
        match &self.route {
            Route::Account(account) => Some(&account.upstream),
            Route::Tool(_) => None,
        }
    }
}

/// A limit with the time it stands until.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Met {
    pub limit: ServiceLimit,
    pub until: UnixTime,
    /// The API the refused request spoke.
    pub api: Option<UpstreamApi>,
}

impl Met {
    /// `limit`, reported at `now`, standing until its named end, or for
    /// `unnamed` without one.
    pub fn of(limit: &UpstreamLimit, now: UnixTime, unnamed: std::time::Duration) -> Self {
        Self {
            limit: limit.limit,
            until: limit.until.unwrap_or(now + unnamed),
            api: limit.api,
        }
    }
}

/// A limit that stands, with the name of the other machine that reported
/// it; none for one this machine's proxies met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub met: Met,
    pub by: Option<String>,
}

/// When requests of a key were last tried while its limit stood.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempts {
    /// When a proxy last reported a refusal of the key's.
    pub refused: UnixTime,
    /// When that refusal's `Retry-After` said to try again.
    pub retry_at: Option<UnixTime>,
    /// When the daemon last probed the key.
    pub probed: Option<UnixTime>,
}

impl Attempts {
    /// The attempts, counting the probe another machine of the hub last
    /// sent at `elsewhere`.
    pub fn probed_elsewhere(self, elsewhere: Option<UnixTime>) -> Self {
        Self {
            probed: self.probed.max(elsewhere),
            ..self
        }
    }

    /// When a request of the key last went: the later of its last refusal
    /// and its last probe.
    pub fn last(&self) -> UnixTime {
        self.probed
            .map_or(self.refused, |probed| probed.max(self.refused))
    }
}

/// The limits the daemon knows of, in memory.
#[derive(Debug, Default)]
pub struct Limits {
    /// The limits each execution's proxy met, by key.
    met: HashMap<ExecutionId, HashMap<Key, Met>>,
    /// The key of the last limit each execution's proxy met, which its
    /// restore waits on.
    last: HashMap<ExecutionId, Key>,
    /// The account each tool's proxy last reported a limit or an answer
    /// of, which its queued agents would send.
    accounts: HashMap<Agent, UpstreamAccount>,
    /// The key each tool's proxy sends that did not resolve, which is not
    /// tried again while config names it.
    unresolved: HashMap<Agent, shoal_core::value::Value>,
    /// When each key's requests were last tried.
    attempts: HashMap<Key, Attempts>,
    /// The execution whose kept request a probe of each key sends, as the
    /// last probe pass chose it.
    probe_requests: HashMap<Key, ExecutionId>,
    /// What this machine shares with a hub's other machines, and what it
    /// heard of theirs.
    shared: Shared,
}

impl Limits {
    /// Keep `met` for `key`, as `execution`'s proxy, of an agent of `tool`,
    /// reported it at `now`; whether it changed.
    pub fn keep(
        &mut self,
        execution: &ExecutionId,
        tool: Option<&Agent>,
        key: Key,
        met: Met,
        now: UnixTime,
    ) -> bool {
        self.learn_account(tool, &key);
        self.last.insert(execution.clone(), key.clone());
        let previous = (self.met.entry(execution.clone()).or_default()).insert(key.clone(), met);
        let changed = previous != Some(met);
        if changed {
            self.shared.met(&key, now);
        }
        changed
    }

    /// Note that a proxy reported a refusal of `key` at `at`, whose
    /// `Retry-After` said to try again at `retry_at`. A refusal without one,
    /// or with an earlier one, leaves the latest time a refusal named.
    pub fn refused(&mut self, key: &Key, at: UnixTime, retry_at: Option<UnixTime>) {
        let attempts = (self.attempts.entry(key.clone())).or_insert(Attempts {
            refused: at,
            retry_at,
            probed: None,
        });
        attempts.refused = attempts.refused.max(at);
        attempts.retry_at = attempts.retry_at.max(retry_at);
    }

    /// Note that the daemon probed `key` at `at`.
    pub fn probed(&mut self, key: &Key, at: UnixTime) {
        let attempts = (self.attempts.entry(key.clone())).or_insert(Attempts {
            refused: at,
            retry_at: None,
            probed: None,
        });
        attempts.probed = Some(at);
    }

    /// When `key`'s requests were last tried, once a refusal was reported.
    pub fn attempts(&self, key: &Key) -> Option<&Attempts> {
        self.attempts.get(key)
    }

    /// Replace the executions whose kept requests probes send with
    /// `requests`, by key.
    pub fn choose_probe_requests(&mut self, requests: HashMap<Key, ExecutionId>) {
        self.probe_requests = requests;
    }

    /// When the daemon probes `key`, whose limit `met` stands, if it will,
    /// counting the probes of the hub's other machines.
    pub fn next_probe(&self, key: &Key, met: &Met) -> Option<UnixTime> {
        let kept = self.probe_requests.contains_key(key);
        let attempts = (self.attempts.get(key))
            .map(|attempts| attempts.probed_elsewhere(self.shared.probed(key)));
        super::probes::next_probe(key, met, attempts.as_ref(), kept)
    }

    /// The execution whose kept request a probe of `key` sends, if any.
    pub fn probe_request(&self, key: &Key) -> Option<&ExecutionId> {
        self.probe_requests.get(key)
    }

    /// Forget when the keys whose limits no longer stand at `now` were
    /// tried, returning those keys.
    pub fn forget_lapsed(&mut self, now: UnixTime) -> Vec<Key> {
        self.shared.forget_lapsed(&self.standing_here(now), now);
        let standing = self.standing(now);
        let lapsed: Vec<Key> = (self.attempts.keys())
            .filter(|key| !standing.contains_key(*key))
            .cloned()
            .collect();
        for key in &lapsed {
            self.attempts.remove(key);
            self.probe_requests.remove(key);
        }
        lapsed
    }

    /// Note the account of `key` as the one `tool`'s proxy sends.
    pub fn learn_account(&mut self, tool: Option<&Agent>, key: &Key) {
        if let (Some(tool), Route::Account(account)) = (tool, &key.route) {
            self.learn_sent_account(tool, account.clone());
        }
    }

    /// Note `account` as the one `tool`'s proxy sends.
    pub fn learn_sent_account(&mut self, tool: &Agent, account: UpstreamAccount) {
        self.accounts.insert(tool.clone(), account);
    }

    /// Note that `key`, which `tool`'s proxy sends, did not resolve.
    pub fn key_unresolved(&mut self, tool: &Agent, key: shoal_core::value::Value) {
        self.unresolved.insert(tool.clone(), key);
    }

    /// The key of `tool`'s proxy that last did not resolve, if any.
    pub fn unresolved_key(&self, tool: &Agent) -> Option<&shoal_core::value::Value> {
        self.unresolved.get(tool)
    }

    /// Forget the limits `execution`'s proxy met, which is gone, returning
    /// them. Its last key stays for its restore.
    pub fn forget(&mut self, execution: &ExecutionId) -> Vec<(Key, Met)> {
        (self.met.remove(execution).into_iter().flatten()).collect()
    }

    /// The executions whose last key it keeps.
    pub fn last_executions(&self) -> Vec<ExecutionId> {
        self.last.keys().cloned().collect()
    }

    /// Forget everything of `execution`, whose record is gone.
    pub fn forget_execution(&mut self, execution: &ExecutionId) {
        self.met.remove(execution);
        self.last.remove(execution);
    }

    /// Lift the limits of `key`, on every execution, returning them. A
    /// lift this machine `found` at `now` is kept for the hub's other
    /// machines while a limit of the key stands.
    pub fn lift(
        &mut self,
        key: &Key,
        found: Option<ReportedLift>,
        now: UnixTime,
    ) -> Vec<(ExecutionId, Met)> {
        if let Some(found) = found.filter(|_| self.standing(now).contains_key(key)) {
            self.shared.found(key, found);
        }
        self.shared.lifted(key);
        self.attempts.remove(key);
        self.probe_requests.remove(key);
        let mut lifted = Vec::new();
        self.met.retain(|execution, met| {
            lifted.extend(met.remove(key).map(|met| (execution.clone(), met)));
            !met.is_empty()
        });
        lifted
    }

    /// Each key's limit that stands at `now`, on this machine or on
    /// another of the hub: the newer of the two.
    pub fn standing(&self, now: UnixTime) -> HashMap<Key, Standing> {
        let mut standing: HashMap<Key, Standing> = (self.standing_here(now).into_iter())
            .map(|(key, met)| (key, Standing { met, by: None }))
            .collect();
        for (key, heard) in self.shared.standing(now) {
            let here = (self.shared.reported(key)).filter(|_| standing.contains_key(key));
            if here.is_some_and(|reported| reported >= heard.value.reported) {
                continue;
            }
            let limit = &heard.value;
            let met = Met {
                limit: limit.limit,
                until: limit.until,
                api: limit.api,
            };
            let by = Some(heard.machine.clone());
            standing.insert(key.clone(), Standing { met, by });
        }
        standing
    }

    /// Each key's limit of this machine's proxies that still stands at
    /// `now`: of several, the one that stands longest.
    fn standing_here(&self, now: UnixTime) -> HashMap<Key, Met> {
        let mut longest: HashMap<Key, Met> = HashMap::new();
        for (key, met) in self.met.values().flatten() {
            if met.until <= now {
                continue;
            }
            let kept = longest.entry(key.clone()).or_insert(*met);
            if met.until > kept.until {
                *kept = *met;
            }
        }
        longest
    }

    /// Take `elsewhere`, what the hub's other machines' reports say now,
    /// at `now`, returning what it brings.
    pub fn take_elsewhere(&mut self, elsewhere: HashMap<Key, Merged>, now: UnixTime) -> Taken {
        self.shared.take(elsewhere, now)
    }

    /// What this machine reports to the hub's other machines at `now`.
    pub fn report(&self, now: UnixTime) -> LimitsReport {
        self.shared.report(&self.standing_here(now), &self.attempts)
    }

    /// The key of the last limit `execution`'s proxy met.
    pub fn last(&self, execution: &ExecutionId) -> Option<&Key> {
        self.last.get(execution)
    }

    /// The account `tool`'s proxy last reported.
    pub fn account(&self, tool: &Agent) -> Option<&UpstreamAccount> {
        self.accounts.get(tool)
    }

    /// The limits `execution`'s proxy met, by key.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(&self, execution: &ExecutionId) -> HashMap<Key, Met> {
        self.met.get(execution).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
