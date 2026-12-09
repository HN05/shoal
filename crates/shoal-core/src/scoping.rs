use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scoping {
    Unscoped,
    Scoped,
}

impl Scoping {
    /// An ancestor's scope for `state` counts, so a cleared scope token does
    /// not unscope a process.
    pub fn inherited(state: &Path, scoped: bool) -> Self {
        Self::when(crate::process::scoped::inherits_scope(state, scoped))
    }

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
