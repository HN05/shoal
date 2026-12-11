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

#[test]
fn a_token_s_record_is_found_by_the_token_but_never_keyed_by_it() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let space = SpaceId::from("work");
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    shoal_store::test_support::seeds::bare_space(&tx, &space)?;
    let token = issue(&tx, &space)?;
    let state = tx.state();
    assert_eq!(super::space(&state, &token), Some(space));
    assert!(
        state.get::<ScopeKind>(&Key::new(token.expose())).is_none(),
        "the record is keyed by the token's text"
    );
    Ok(())
}
