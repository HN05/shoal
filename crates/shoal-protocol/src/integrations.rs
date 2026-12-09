shoal_states::states!(
    IntegrationKind: ValueEnum {
        Claude => "claude",
        Codex => "codex",
        None => "none",
    }
);

impl IntegrationKind {
    pub fn reports_turn_ends(self) -> bool {
        self != Self::None
    }
}
