//! The scope a `shoal` command's requests carry, as its client holds it.
use super::*;

fn carried(daemon: &CommandPaths) -> Option<ScopeToken> {
    request_to(daemon, DaemonMethod::Status).scope
}

fn client(scope: Option<&str>) -> CommandPaths {
    CommandPaths::new(
        Paths::for_test("/tmp/shoal-scope"),
        scope.map(ScopeToken::from),
    )
}

#[test]
fn requests_carry_the_scope_the_client_was_built_with() {
    assert_eq!(carried(&client(None)), None);
    assert_eq!(carried(&client(Some("own"))), Some(ScopeToken::from("own")));
}

#[test]
fn a_grant_covers_every_clone_of_the_command_client_but_not_its_own_right() {
    let command = client(Some("own"));
    let passed_down = command.clone();
    command.hold_grant(ScopeToken::from("granted"));
    assert_eq!(carried(&passed_down), Some(ScopeToken::from("granted")));
    assert!(passed_down.is_scoped());
    let own = passed_down.in_own_right();
    assert_eq!(carried(&own), Some(ScopeToken::from("own")));
    command.hold_grant(ScopeToken::from("later"));
    assert_eq!(carried(&own), Some(ScopeToken::from("own")));
}

#[test]
fn a_space_scope_replaces_the_inherited_scope_and_drops_a_grant() {
    let command = client(Some("own"));
    command.hold_grant(ScopeToken::from("granted"));
    let space = command.in_space_scope(ScopeToken::from("space"));
    assert_eq!(carried(&space), Some(ScopeToken::from("space")));
    assert_eq!(
        carried(&space.in_own_right()),
        Some(ScopeToken::from("space"))
    );
}

/// Supervision whose approval to reach a space grants the token `reached`.
struct Granting;

impl Supervision for Granting {
    fn owner(&self, _: &Paths) -> Option<Identity> {
        None
    }

    fn waiting_for_update(&self) {}

    fn waiting_for_restart(&self) {}

    fn reach<'a>(
        &'a self,
        _: &'a Paths,
        _: Option<ScopeToken>,
        _: &'a OutsideReach,
    ) -> Reaching<'a> {
        Box::pin(async { Ok(Some(ScopeToken::from("reached"))) })
    }
}

/// The grant to reach a space outside the scope covers the refused request
/// and the command's later ones, through every clone of its client.
#[tokio::test]
async fn reaching_a_space_grants_the_command_client_its_scope() -> Result<()> {
    supervise(&Granting);
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let daemon = answering(&paths, vec![outside(), Body::Ok])?;
    let command = CommandPaths::new(paths, Some(ScopeToken::from("own")));
    let passed_down = command.clone();
    call(&passed_down, DaemonMethod::Status).await?;
    let scopes = daemon.await??;
    let expected = ["own", "reached"].map(|token| Some(ScopeToken::from(token)));
    assert_eq!(scopes, expected);
    assert_eq!(carried(&command), Some(ScopeToken::from("reached")));
    Ok(())
}
