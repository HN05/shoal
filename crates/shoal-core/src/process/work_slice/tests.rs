use super::*;

#[test]
fn the_slice_lies_below_the_users_service_manager() {
    let terminal = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/t-1\n";
    assert_eq!(
        manager_group(Some(terminal), 1000),
        "user.slice/user-1000.slice/user@1000.service"
    );
    // A login session's processes lie outside the manager's group.
    let login = "0::/user.slice/user-1000.slice/session-3.scope\n";
    for own in [Some(login), None] {
        assert_eq!(
            manager_group(own, 1000),
            "user.slice/user-1000.slice/user@1000.service"
        );
    }
}

#[test]
fn a_process_in_a_scope_of_the_slice_is_in_it() {
    let scoped = "0::/user.slice/user-1000.slice/user@1000.service/shoal.slice/shoal-work.slice/run-p1-i2.scope\n";
    let terminal = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/t-1\n";
    assert!(in_slice(scoped));
    assert!(!in_slice(terminal));
}

#[test]
fn a_spaces_working_set_sums_the_scopes_named_for_it() {
    let slice = tempfile::tempdir().unwrap();
    let space = SpaceId::from("3dd4fd2c-1a61-4797-a359-6f1ec40e8d71");
    let scope = |unit: &str, working_set: u64| {
        let group = slice.path().join(unit);
        std::fs::create_dir(&group).unwrap();
        let cache = 1 << 30;
        let files = [
            ("memory.current", format!("{}\n", working_set + cache)),
            ("memory.stat", format!("inactive_file {cache}\n")),
        ];
        for (name, text) in files {
            std::fs::write(group.join(name), text).unwrap();
        }
    };
    assert_eq!(working_set_in(slice.path(), &space).unwrap(), None);
    scope(&format!("shoal-{space}-1f2e.scope"), 3 << 30);
    scope(&format!("shoal-{space}-9a8b.scope"), 1 << 30);
    scope(
        "shoal-0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0-1f2e.scope",
        5 << 30,
    );
    // A scope whose processes have just ended holds nothing.
    std::fs::create_dir(slice.path().join(format!("shoal-{space}-77aa.scope"))).unwrap();
    assert_eq!(working_set_in(slice.path(), &space).unwrap(), Some(4 << 30));
    let gone = slice.path().join("gone");
    assert_eq!(working_set_in(&gone, &space).unwrap(), None);
}
