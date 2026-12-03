//! The scope token a process inherited, which its client carries from
//! startup.
use super::{Environment, SCOPE_TOKEN};
use crate::scope_tokens::ScopeToken;

/// The scope token of [`SCOPE_TOKEN`] in `env`, the environment the process
/// inherited; `None` for the user's own processes.
pub fn inherited_scope(env: &Environment) -> Option<ScopeToken> {
    env.var(SCOPE_TOKEN)
        .map(|token| ScopeToken::from(token.to_owned()))
}
