use super::*;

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

#[tokio::test]
async fn a_token_s_interest_wakes_only_on_its_own_revocation() -> anyhow::Result<()> {
    let fixture = crate::stand_in::Fixture::new().await;
    let store = fixture.store();
    let space = SpaceId::from("work");
    let (watched, other) = store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            Ok((issue(tx, &space)?, issue(tx, &space)?))
        })
        .await?;
    let mut watch = store.watch_records([fixture.coordination.scope_interest(&watched)]);

    let space = SpaceId::from("work");
    store.write(move |tx| revoke(tx, &space, &other)).await?;
    assert!(
        watch.drain().is_none(),
        "another token's revocation woke it"
    );

    let space = SpaceId::from("work");
    store.write(move |tx| revoke(tx, &space, &watched)).await?;
    assert!(watch.drain().is_some(), "its own revocation left it asleep");
    Ok(())
}
