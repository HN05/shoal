use super::*;

/// The issued token `issued` and the agent's `carried`, as a space's rows
/// list them.
fn mixed() -> Vec<(ScopeToken, bool)> {
    vec![
        (ScopeToken::from("issued"), false),
        (ScopeToken::from("carried"), true),
    ]
}

#[test]
fn the_agent_s_token_and_the_issued_ones_are_told_apart() {
    let carried: Vec<ScopeToken> = carried_by(mixed(), true).collect();
    let issued: Vec<ScopeToken> = carried_by(mixed(), false).collect();
    assert!(
        carried == [ScopeToken::from("carried")],
        "the agent's token"
    );
    assert!(issued == [ScopeToken::from("issued")], "the issued tokens");
}
