//! Whether a command runs in the user's own terminal or in a process that
//! inherits a space's scope, as the process reads it from its environment.
use std::path::Path;

/// Whether a command runs unscoped, in the user's own terminal, or scoped,
/// in a process that inherits a space's scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scoping {
    Unscoped,
    Scoped,
}

impl Scoping {
    /// Scoped when this process, `scoped` when its requests carry a space's
    /// scope, or an ancestor carries scope for the `state` directory, so a
    /// cleared scope token does not unscope it.
    pub fn inherited(state: &Path, scoped: bool) -> Self {
        Self::when(crate::process::scoped::inherits_scope(state, scoped))
    }

    /// Scoped when the process that inherited `env`, `scoped` when its
    /// requests carry a space's scope, carries a scope that names its own
    /// workspace; a chat's scope names none.
    pub fn of_workspace(env: &crate::env::Environment, scoped: bool) -> Self {
        Self::when(crate::env::workspace_scope(env, scoped))
    }

    fn when(scoped: bool) -> Self {
        match scoped {
            true => Self::Scoped,
            false => Self::Unscoped,
        }
    }
}
