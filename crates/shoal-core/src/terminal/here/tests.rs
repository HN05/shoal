use super::*;

/// The environment of a process in tmux pane `%3`, inside zmx session
/// `work`, as a launch that nested the session there marks it when
/// `nested`.
fn in_zmx_in_tmux(nested: bool) -> Environment {
    let env = Environment::from_iter([
        ("TMUX", "/tmp/tmux-1000/default,4242,0"),
        ("TMUX_PANE", "%3"),
        ("ZMX_SESSION", "work"),
    ]);
    match nested {
        true => env.with([(env::NESTED_SESSION, "zmx")]),
        false => env,
    }
}

#[test]
fn a_nested_session_runs_in_the_place_it_is_attached_in() {
    let place = current_origin(&in_zmx_in_tmux(true)).unwrap();
    assert_eq!((place.host, place.id()), (HostName::Tmux, "%3"));
    let nested = place.nested.unwrap();
    assert_eq!((nested.host, nested.id()), (HostName::Zmx, "work"));
}

#[test]
fn a_session_nobody_nested_is_the_place_itself() {
    // zmx claims a terminal before tmux, as the user's own session there.
    let place = current_origin(&in_zmx_in_tmux(false)).unwrap();
    assert_eq!((place.host, place.id()), (HostName::Zmx, "work"));
    assert_eq!(place.nested, None);
}

#[test]
fn the_host_of_the_place_a_session_nests_in_serves_the_terminal() {
    let config = crate::config::Config::from_toml("[terminal.tmux]\nenabled = true\n").unwrap();
    let settings = config
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap();
    let nested = in_zmx_in_tmux(true);
    assert_eq!(
        super::super::current(&settings, &nested).host.name(),
        HostName::Tmux
    );
    let own = in_zmx_in_tmux(false);
    assert_eq!(
        super::super::current(&settings, &own).host.name(),
        HostName::Zmx
    );
}
