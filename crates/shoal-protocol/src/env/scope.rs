use super::{Environment, SCOPE_TOKEN};
use crate::scope_tokens::ScopeToken;

pub fn inherited_scope(env: &Environment) -> Option<ScopeToken> {
    env.var(SCOPE_TOKEN)
        .map(|token| ScopeToken::from(token.to_owned()))
}
