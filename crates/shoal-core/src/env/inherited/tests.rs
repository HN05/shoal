use super::*;

#[test]
fn agents_default_to_json_unless_their_launcher_carries_a_setting() {
    for setting in [None, Some("")] {
        assert_eq!(
            agent_output_under(setting.map(OsStr::new)),
            Some((OUTPUT, "json"))
        );
    }
    for setting in ["text", "invalid"] {
        assert_eq!(agent_output_under(Some(OsStr::new(setting))), None);
    }
}

#[test]
fn port_exports_are_the_port_variables_and_the_reserved_names() {
    let env = Environment::from_iter([
        ("SHOAL_PORT_WEB", "3000"),
        (RESERVED_PORT_ENV, "PORT:HOME:SHOAL_SPACE:SHOAL_PORT_WEB"),
    ]);
    assert_eq!(
        inherited_port_exports(&env),
        [OsString::from("PORT"), "SHOAL_PORT_WEB".into()]
    );
}

#[test]
fn work_for_another_process_goes_without_the_inherited_secrets() {
    let env = Environment::from_iter([
        (SECRET_ENV, "TOKEN:PATH"),
        (SECRET_TOOLS, "/launchers"),
        ("TOKEN", "secret"),
        ("PATH", "/launchers:/usr/bin"),
        ("HOME", "/home/user"),
    ]);
    let kept = without_secrets(&env);
    assert_eq!(
        kept,
        BTreeMap::from([
            ("HOME".to_owned(), "/home/user".to_owned()),
            ("PATH".to_owned(), "/usr/bin".to_owned()),
        ])
    );
}

#[test]
fn work_for_another_process_goes_without_what_this_one_was_handed() {
    let env = Environment::from_iter([
        (crate::env::QUEUE_ENTRY, "entry"),
        (crate::env::PLACE_PLAN, "{}"),
        (crate::env::RELEASE_LOCKS, "3"),
        ("GIT_DIR", "/hook/.git"),
        ("HOME", "/home/user"),
    ]);
    assert_eq!(
        without_secrets(&env),
        BTreeMap::from([("HOME".to_owned(), "/home/user".to_owned())])
    );
}

#[test]
fn only_a_space_without_a_worktree_is_a_chat() {
    let chat = Environment::from_iter([(SPACE, "chat")]);
    assert_eq!(
        own_space_without_worktree(&chat),
        Some(SpaceId::from("chat".to_owned()))
    );
    let workspace = chat.with([(WORKSPACE_PATH, "/work")]);
    assert_eq!(
        own_space(&workspace),
        Some(SpaceId::from("chat".to_owned()))
    );
    assert_eq!(own_space_without_worktree(&workspace), None);
    assert_eq!(own_workspace(&workspace), own_space(&workspace));
    assert_eq!(own_workspace(&chat), None);
    assert_eq!(own_space(&Environment::from_iter([(SPACE, "")])), None);
}
