//! The upstream limits proxies reported, by the execution whose proxy met
//! each and the key it belongs to, with the key each execution last met
//! and the account each tool's proxy sends.
use std::collections::HashMap;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{
    LimitKey, ServiceLimit, UpstreamAccount, UpstreamApi, UpstreamLimit,
};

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
}

impl Limits {
    /// Keep `met` for `key`, as `execution`'s proxy, of an agent of `tool`,
    /// reported it; whether it changed.
    pub fn keep(
        &mut self,
        execution: &ExecutionId,
        tool: Option<&Agent>,
        key: Key,
        met: Met,
    ) -> bool {
        self.learn_account(tool, &key);
        self.last.insert(execution.clone(), key.clone());
        let previous = (self.met.entry(execution.clone()).or_default()).insert(key, met);
        previous != Some(met)
    }

    /// Note the account of `key` as the one `tool`'s proxy sends.
    pub fn learn_account(&mut self, tool: Option<&Agent>, key: &Key) {
        if let (Some(tool), Route::Account(account)) = (tool, &key.route) {
            self.accounts.insert(tool.clone(), account.clone());
        }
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

    /// Lift the limits of `key`, on every execution, returning them.
    pub fn lift(&mut self, key: &Key) -> Vec<(ExecutionId, Met)> {
        let mut lifted = Vec::new();
        self.met.retain(|execution, met| {
            lifted.extend(met.remove(key).map(|met| (execution.clone(), met)));
            !met.is_empty()
        });
        lifted
    }

    /// Each key's limit that still stands at `now`: of several, the one
    /// that stands longest.
    pub fn standing(&self, now: UnixTime) -> HashMap<Key, Met> {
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
