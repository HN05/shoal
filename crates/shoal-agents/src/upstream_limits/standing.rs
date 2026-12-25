use std::collections::HashMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{
    LimitKey, ServiceLimit, UpstreamAccount, UpstreamApi, UpstreamLimit,
};
use shoal_protocol::hub::upstream_limits::{LimitsReport, ReportedLift};

use super::sharing::{Shared, Taken, merge::Merged};
use crate::time::UnixTime;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Route {
    Account(UpstreamAccount),
    /// The daemon cannot tell logins apart, so the tool that sent them stands
    /// for it on this machine.
    Tool(Agent),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub route: Route,
    pub model: Option<String>,
}

impl Key {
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

    /// `None` for one that sends each agent's own login, whose reports name no
    /// account.
    pub fn limit_key(&self) -> Option<LimitKey> {
        match &self.route {
            Route::Account(account) => Some(LimitKey {
                account: Some(account.clone()),
                model: self.model.clone(),
            }),
            Route::Tool(_) => None,
        }
    }

    pub fn upstream(&self) -> Option<&str> {
        match &self.route {
            Route::Account(account) => Some(&account.upstream),
            Route::Tool(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Met {
    pub limit: ServiceLimit,
    pub until: UnixTime,
    pub api: Option<UpstreamApi>,
}

impl Met {
    pub fn of(limit: &UpstreamLimit, now: UnixTime, unnamed: std::time::Duration) -> Self {
        Self {
            limit: limit.limit,
            until: limit.until.unwrap_or(now + unnamed),
            api: limit.api,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub met: Met,
    pub by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempts {
    pub refused: UnixTime,
    pub retry_at: Option<UnixTime>,
    pub probed: Option<UnixTime>,
}

impl Attempts {
    pub fn probed_elsewhere(self, elsewhere: Option<UnixTime>) -> Self {
        Self {
            probed: self.probed.max(elsewhere),
            ..self
        }
    }

    pub fn last(&self) -> UnixTime {
        self.probed
            .map_or(self.refused, |probed| probed.max(self.refused))
    }
}

#[derive(Debug, Default)]
pub struct Limits {
    met: HashMap<ExecutionId, HashMap<Key, Met>>,
    /// The restore of the execution waits on it.
    last: HashMap<ExecutionId, Key>,
    accounts: HashMap<Agent, UpstreamAccount>,
    /// Not tried again while config names it.
    unresolved: HashMap<Agent, shoal_core::value::Value>,
    attempts: HashMap<Key, Attempts>,
    probe_requests: HashMap<Key, ExecutionId>,
    shared: Shared,
}

impl Limits {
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

    /// A refusal without a `Retry-After`, or with an earlier one, leaves the
    /// latest time a refusal named.
    pub fn refused(&mut self, key: &Key, at: UnixTime, retry_at: Option<UnixTime>) {
        let attempts = (self.attempts.entry(key.clone())).or_insert(Attempts {
            refused: at,
            retry_at,
            probed: None,
        });
        attempts.refused = attempts.refused.max(at);
        attempts.retry_at = attempts.retry_at.max(retry_at);
    }

    pub fn probed(&mut self, key: &Key, at: UnixTime) {
        let attempts = (self.attempts.entry(key.clone())).or_insert(Attempts {
            refused: at,
            retry_at: None,
            probed: None,
        });
        attempts.probed = Some(at);
    }

    pub fn attempts(&self, key: &Key) -> Option<&Attempts> {
        self.attempts.get(key)
    }

    pub fn choose_probe_requests(&mut self, requests: HashMap<Key, ExecutionId>) {
        self.probe_requests = requests;
    }

    pub fn next_probe(&self, key: &Key, met: &Met) -> Option<UnixTime> {
        let kept = self.probe_requests.contains_key(key);
        let attempts = (self.attempts.get(key))
            .map(|attempts| attempts.probed_elsewhere(self.shared.probed(key)));
        super::probes::next_probe(key, met, attempts.as_ref(), kept)
    }

    pub fn probe_request(&self, key: &Key) -> Option<&ExecutionId> {
        self.probe_requests.get(key)
    }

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

    pub fn learn_account(&mut self, tool: Option<&Agent>, key: &Key) {
        if let (Some(tool), Route::Account(account)) = (tool, &key.route) {
            self.learn_sent_account(tool, account.clone());
        }
    }

    pub fn learn_sent_account(&mut self, tool: &Agent, account: UpstreamAccount) {
        self.accounts.insert(tool.clone(), account);
    }

    pub fn key_unresolved(&mut self, tool: &Agent, key: shoal_core::value::Value) {
        self.unresolved.insert(tool.clone(), key);
    }

    pub fn unresolved_key(&self, tool: &Agent) -> Option<&shoal_core::value::Value> {
        self.unresolved.get(tool)
    }

    pub fn forget(&mut self, execution: &ExecutionId) -> Vec<(Key, Met)> {
        (self.met.remove(execution).into_iter().flatten()).collect()
    }

    pub fn last_executions(&self) -> Vec<ExecutionId> {
        self.last.keys().cloned().collect()
    }

    pub fn forget_execution(&mut self, execution: &ExecutionId) {
        self.met.remove(execution);
        self.last.remove(execution);
    }

    /// A lift this machine `found` at `now` is kept for the hub's other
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

    pub fn take_elsewhere(&mut self, elsewhere: HashMap<Key, Merged>, now: UnixTime) -> Taken {
        self.shared.take(elsewhere, now)
    }

    pub fn report(&self, now: UnixTime) -> LimitsReport {
        self.shared.report(&self.standing_here(now), &self.attempts)
    }

    pub fn last(&self, execution: &ExecutionId) -> Option<&Key> {
        self.last.get(execution)
    }

    pub fn account(&self, tool: &Agent) -> Option<&UpstreamAccount> {
        self.accounts.get(tool)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn of(&self, execution: &ExecutionId) -> HashMap<Key, Met> {
        self.met.get(execution).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
