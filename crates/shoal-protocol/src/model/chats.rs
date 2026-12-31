pub fn chat_mode() -> crate::config::modes::ModeName {
    crate::config::modes::ModeName::CHAT
}

impl super::Space {
    /// The mode its agent started in, which its restores keep: `chat` for
    /// a space without a worktree recorded without one.
    pub fn agent_mode(&self) -> crate::config::modes::ModeName {
        self.mode.clone().unwrap_or_else(chat_mode)
    }
}
