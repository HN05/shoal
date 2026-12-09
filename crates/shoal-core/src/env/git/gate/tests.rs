use std::ffi::OsString;

use shoal_protocol::env::{UNGATED_GIT_CONFIG_NOSYSTEM, UNGATED_GIT_CONFIG_SYSTEM};

use super::ungating;

fn lookup<'a>(variables: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    |name| {
        (variables.iter())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| OsString::from(value))
    }
}

fn sets<'a>(
    variables: &'a [(&str, Option<&str>)],
) -> impl Fn(&str) -> Option<Option<OsString>> + 'a {
    |name| {
        (variables.iter())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| value.map(OsString::from))
    }
}

fn gate(system: &'static str, no_system: &'static str) -> [(&'static str, &'static str); 3] {
    [
        ("GIT_CONFIG_SYSTEM", "/gate/gitconfig"),
        (UNGATED_GIT_CONFIG_SYSTEM, system),
        (UNGATED_GIT_CONFIG_NOSYSTEM, no_system),
    ]
}

#[test]
fn ungating_restores_what_the_gate_recorded_under_the_commands_own_settings() {
    let changes = |set: &[(&str, Option<&str>)], inherited: &[(&str, &str)]| {
        let mut changes = ungating(sets(set), lookup(inherited));
        changes.sort();
        changes
    };
    let restored = |system: Option<&str>, no_system: Option<&str>| {
        let mut changes = vec![
            (UNGATED_GIT_CONFIG_SYSTEM, None),
            (UNGATED_GIT_CONFIG_NOSYSTEM, None),
            ("GIT_CONFIG_SYSTEM", system.map(OsString::from)),
            ("GIT_CONFIG_NOSYSTEM", no_system.map(OsString::from)),
        ];
        changes.sort();
        changes
    };
    assert_eq!(changes(&[], &[]), []);
    assert_eq!(changes(&[], &gate("-", "=1")), restored(None, Some("1")));
    let space = [("GIT_CONFIG_SYSTEM", Some("/space/gitconfig"))];
    let mut kept = restored(None, Some("1"));
    kept.retain(|(name, _)| *name != "GIT_CONFIG_SYSTEM");
    assert_eq!(changes(&space, &gate("-", "=1")), kept);
    let own = [
        ("GIT_CONFIG_SYSTEM", Some("/gate/gitconfig")),
        (UNGATED_GIT_CONFIG_SYSTEM, Some("=/opt/gitconfig")),
        (UNGATED_GIT_CONFIG_NOSYSTEM, Some("-")),
    ];
    assert_eq!(changes(&own, &[]), restored(Some("/opt/gitconfig"), None));
}
