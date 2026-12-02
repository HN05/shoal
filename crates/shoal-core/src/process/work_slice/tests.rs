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
    let scoped = "0::/user.slice/user-1000.slice/user@1000.service/shoal.slice/shoal-work.slice/shoal-work-task.slice/run-p1-i2.scope\n";
    let terminal = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/rex.service/t-1\n";
    assert!(in_slice(scoped));
    assert!(!in_slice(terminal));
}

#[test]
fn each_tier_but_the_daemons_runs_in_a_slice_nested_in_the_work_slice() {
    assert_eq!(tier_slice(Tier::Daemon), None);
    // systemd nests a slice in the one its name extends, so the work
    // slice's memory cap covers both tiers.
    let parent = SLICE.strip_suffix(".slice").unwrap();
    let agent = tier_slice(Tier::Agent).unwrap();
    let work = tier_slice(Tier::Work).unwrap();
    assert_ne!(agent, work);
    for slice in [agent, work] {
        let name = slice.strip_suffix(".slice").unwrap();
        assert_eq!(name.rsplit_once('-').unwrap().0, parent, "{slice}");
    }
}

#[test]
fn a_scope_names_its_space_in_a_tiers_slice_or_the_slice_itself() {
    let space = "3dd4fd2c-1a61-4797-a359-6f1ec40e8d71";
    let work = "0::/user.slice/user-1000.slice/user@1000.service/shoal.slice/shoal-work.slice";
    let unit = format!("shoal-{space}-1f2e.scope");
    for tier in ["shoal-work-agent.slice/", "shoal-work-task.slice/", ""] {
        let groups = format!("{work}/{tier}{unit}\n");
        assert_eq!(scope_space(&groups), Some(space), "{groups}");
    }
    let unnamed = format!("{work}/shoal-work-task.slice/run-p1-i2.scope\n");
    assert_eq!(scope_space(&unnamed), None);
}

#[test]
fn a_spaces_working_set_sums_the_scopes_named_for_it() {
    let slice = tempfile::tempdir().unwrap();
    let space = SpaceId::from("3dd4fd2c-1a61-4797-a359-6f1ec40e8d71");
    let scope = |parent: &str, unit: &str, working_set: u64| {
        let group = slice.path().join(parent).join(unit);
        std::fs::create_dir_all(&group).unwrap();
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
    let (agent, task) = ("shoal-work-agent.slice", "shoal-work-task.slice");
    scope(agent, &format!("shoal-{space}-1f2e.scope"), 3 << 30);
    scope(task, &format!("shoal-{space}-9a8b.scope"), 1 << 30);
    // A previous version's wrapper starts its scope in the slice itself.
    scope("", &format!("shoal-{space}-5c6d.scope"), 2 << 30);
    scope(
        task,
        "shoal-0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0-1f2e.scope",
        5 << 30,
    );
    // A scope whose processes have just ended holds nothing.
    std::fs::create_dir(
        slice
            .path()
            .join(task)
            .join(format!("shoal-{space}-77aa.scope")),
    )
    .unwrap();
    assert_eq!(working_set_in(slice.path(), &space).unwrap(), Some(6 << 30));
    let gone = slice.path().join("gone");
    assert_eq!(working_set_in(&gone, &space).unwrap(), None);
}
