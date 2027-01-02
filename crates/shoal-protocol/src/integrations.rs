shoal_states::states!(
    IntegrationKind: ValueEnum {
        Claude => "claude",
        Codex => "codex",
        Acp => "acp",
        None => "none",
    }
);

impl IntegrationKind {
    pub fn reports_turn_ends(self) -> bool {
        self != Self::None
    }

    pub fn reports_sessions(self) -> bool {
        self != Self::None
    }
}
