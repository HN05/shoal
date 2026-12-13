//! Learning the account a keyed proxy sends from the fingerprint of its key,
//! for the queued agents whose tool's proxy no report named an account for.
//! A key may be a command, such as a password manager's, so the daemon
//! resolves it outside admission and tries a key that failed no more while
//! config names it.
use shoal_core::value::Value;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::UpstreamAccount;

use super::QueuedSender;
use super::standing::Limits;
use crate::Agents;
use crate::follow_ups::FollowUps;
use crate::log;

/// A keyed proxy whose account no report named yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    pub tool: Agent,
    pub upstream: String,
    pub key: Value,
}

/// The tools of `senders` whose keyed proxies send an account `limits` has
/// not learned, once each, but those whose key did not resolve as config
/// names it now.
pub fn unknown(limits: &Limits, senders: &[QueuedSender]) -> Vec<Unknown> {
    let mut unknown: Vec<Unknown> = Vec::new();
    for sender in senders {
        let shoal_core::proxy::Route::Keyed { upstream } = &sender.route else {
            continue;
        };
        let Some(key) = &sender.key else {
            continue;
        };
        let known = limits.account(&sender.tool).is_some();
        let failed = limits.unresolved_key(&sender.tool) == Some(key);
        let listed = unknown.iter().any(|unknown| unknown.tool == sender.tool);
        if !(known || failed || listed) {
            unknown.push(Unknown {
                tool: sender.tool.clone(),
                upstream: upstream.clone(),
                key: key.clone(),
            });
        }
    }
    unknown
}

impl Agents {
    /// Learn the account each of `unknown` sends from its key, and let the
    /// queue decide again once one is learned.
    pub(crate) async fn learn_proxy_accounts(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        unknown: Vec<Unknown>,
    ) {
        let mut learned = false;
        for Unknown {
            tool,
            upstream,
            key,
        } in unknown
        {
            match (self.config.values())
                .resolve("the proxy's key", &key)
                .await
            {
                Ok(resolved) => {
                    let account = UpstreamAccount {
                        upstream,
                        account: shoal_core::accounts::fingerprint(&resolved),
                    };
                    (self.upstream_limits.lock().unwrap()).learn_sent_account(&tool, account);
                    learned = true;
                }
                Err(error) => {
                    log!(
                        "the key of {tool}'s proxy did not resolve, so its account stays unknown: {error:#}"
                    );
                    (self.upstream_limits.lock().unwrap()).key_unresolved(&tool, key);
                }
            }
        }
        if learned {
            self.follow_up(daemon, FollowUps::wake_queue()).await;
        }
    }
}

#[cfg(test)]
mod tests;
